//! Gosec's taint engine — **G702 / G703 / G704 / G705 / G706 / G710** (SSA).
//!
//! Port of securego/gosec v2.26.1 `taint/taint.go` plus the four rule
//! configurations that drive it (`analyzers/commandinjection.go`,
//! `analyzers/pathtraversal.go`, `analyzers/loginjection.go`,
//! `analyzers/openredirect.go`). One engine, four tables:
//!
//! | id | what | sinks |
//! |---|---|---|
//! | G702 | Command injection | `os/exec.Command*`, `syscall.Exec` / `ForkExec` / `StartProcess`, `os.StartProcess` |
//! | G703 | Path traversal | the `os` / `io/ioutil` / `path/filepath` file API, plus `http.ServeFile{,FS}` |
//! | G704 | SSRF | `http.Get`/`Post`/`Head`/`PostForm`, `http.NewRequest{,WithContext}`, the `(*http.Client)` methods, `net.Dial{,Timeout}`, `net.LookupHost`, `httputil.NewSingleHostReverseProxy` |
//! | G706 | Log injection | `log.*`, and `log/slog`'s level functions (plus `*Context` / `Log` / `LogAttrs`) and `(*slog.Logger)` methods — **message argument only** |
//! | G705 | XSS | `(http.ResponseWriter).Write`, the `fmt.Fprint*` / `io.WriteString` family **when the writer is an `http.ResponseWriter`**, and the `html/template` unsafe-string conversions |
//! | G710 | Open redirect | `http.Redirect`, **URL argument only** |
//!
//! ## What a source is
//!
//! Two kinds, and the difference decides most findings.
//!
//! A **function source** (`os.Getenv`, `os.ReadFile`, and the `os.Args` global)
//! taints its result wherever it is called. A **type source** — `*http.Request`,
//! `*url.URL`, `url.Values`, `*bufio.Reader`, `*bufio.Scanner` — taints nothing
//! by itself: only a *parameter* of that type is tainted, and only when the
//! function may be reached from outside the analysed package. `http.NewRequest`
//! with a hard-coded URL is not a source, and that is the point of the
//! distinction ([`Taint::is_tainted`]'s header in upstream).
//!
//! "May be reached from outside" is answered by the call graph: a function with
//! no callers is an entry point, and so is an exported bare function, because a
//! framework can register one through dispatch the graph cannot see. Everything
//! else has to earn its taint from an actual caller — which is how a handler's
//! `*http.Request` reaches a helper three calls down, and how a `string`
//! parameter that was never a source type gets tainted at all.
//!
//! **A field read is the exception**: `r.URL.Path` on a source-typed *parameter*
//! is tainted unconditionally, with no entry-point test
//! (`isFieldAccessTainted`, CASE 1). syncthing's `rhost := r.RemoteAddr` is that
//! shape.
//!
//! ## The call graph, and which functions are even in it
//!
//! Upstream runs `cha.CallGraph(prog)` — and CHA's node set is
//! `ssautil.AllFunctions`, a **reachability** set, not "every function".
//! It is seeded with package-level functions, the methods of *exported* types,
//! and the methods of types that were converted to an interface somewhere
//! (`Program.RuntimeTypes`). A method of an unexported type that is never boxed
//! is in none of those, so it is not in the graph at all — and that decides
//! findings, because `isParameterTainted` reads the graph:
//!
//! ```go
//! type rec struct{}
//! func (p *rec) sink(id string)  { log.Printf("got %s", id) }        // silent
//! func (p *rec) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }
//! ```
//!
//! `handler` is not a node, so `sink` has no incoming edge and its `id` never
//! learns it came from a request. Make `rec` exported, or register it as an
//! `http.Handler` — syncthing's `crashReceiver` does — and the same code
//! reports. The node set here is guff's port of the same walk, less the methods
//! of other packages' types that can neither call into this one nor be asked
//! about ([`guff_ssa::ssautil::all_functions_reaching_source`]).
//!
//! Edges come from every `Call` / `Go` / `Defer` in those functions. CHA
//! resolves three kinds of callee and so does this: a static one; an interface
//! invoke, over-approximated to that method of every type implementing the
//! interface; and a
//! call through a **func-typed value**, over-approximated to every bare
//! function whose signature matches. The third is not a corner case —
//! syncthing's `unixConfigDir(…, fileExists)` calls `os.Lstat` through a
//! parameter, and without those edges the path never reaches the sink.
//!
//! ## Deliberate difference: an invoke that matches no receiver sink
//!
//! `isSinkCall` tries the invoke branch and then **falls through** to the
//! static-callee one. For an invoke `StaticCallee()` is nil, so the variables it
//! would have set keep the values the invoke branch left in them — the
//! *interface's* package and the method name — and the final loop can then
//! match a **package-level** sink against a method call. `(pkg.I).Open` would
//! satisfy a `pkg.Open` sink.
//!
//! This stops at the invoke branch instead. Across the five tables the
//! difference is unreachable: every sink names a stdlib package, and no stdlib
//! interface has a method whose name matches a package-level sink in the same
//! package. Adding a table that broke that would be the thing to re-read this
//! for.
//!
//! ## Variadic arguments
//!
//! go/ssa packs a variadic call's arguments into a fresh array and passes one
//! `*ssa.Slice`; guff passes them individually and records the spread in
//! `CallCommon::ellipsis`. Everything here that reads `call.Call.Args` goes
//! through [`Taint::operands`], which folds the tail back into one operand:
//! argument indices then line up with the callee's parameters and with
//! `CheckArgs`, and the walks that cannot see through the packed slice
//! (`isCalleValueTainted`, `valueReachableFromParams`) stop there as upstream's.

use std::collections::{HashMap, HashSet};

use guff_analysis::callcheck::{render_type, static_callee};
use guff_analysis::referrers;
use guff_ssa::arena::ArenaId;
use guff_ssa::function::{BuildStrategy, Function};
use guff_ssa::ids::{FuncId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::api_predicates::api_implements;
use guff_types::arena::{ObjectData, TypeData};
use guff_types::pointer::new_pointer;
use guff_types::{ObjectId, TypeId};

/// `maxTaintDepth`.
const MAX_TAINT_DEPTH: u32 = 50;
/// `maxCallerEdges`: CHA fans an interface call out to every implementation, so
/// upstream stops looking after 1024 incoming edges (gosec v2.30.0; 32 before).
/// Only edges whose call has the argument count toward the cap.
const MAX_CALLER_EDGES: usize = 1024;

/// A type whose *parameters* carry attacker-controlled data.
struct TypeSource {
    pkg: &'static str,
    name: &'static str,
}

/// A function (or package-level variable) whose result is always tainted.
struct FuncSource {
    pkg: &'static str,
    name: &'static str,
}

struct Sink {
    pkg: &'static str,
    /// Receiver type name for a method sink (`ResponseWriter`); empty for a
    /// package-level function. Upstream's key is `(pkg.Recv).Method` vs
    /// `pkg.Method`, and the two are matched by different branches: a method
    /// sink on an *interface* is an SSA invoke, which has no static callee at
    /// all.
    receiver: &'static str,
    method: &'static str,
    /// The method sink is declared on `*T` rather than `T`. Only consulted for
    /// a static method call; upstream's invoke branch ignores it, because an
    /// interface method has no pointer-ness to compare against. G704's
    /// `(*http.Client)` methods and G706's `(*slog.Logger)` methods set it; the
    /// static branch compares it so a `(T).M` sink cannot match a `(*T).M` call.
    pointer: bool,
    /// Argument positions to check. Empty means every argument, which is what
    /// most of gosec's sinks say — `os.WriteFile(path, data, perm)` fires on
    /// tainted *content* as much as on a tainted path.
    ///
    /// For a **static** method call the receiver is `args[0]`, so a method
    /// sink's indices are shifted by one. For an **invoke** it is not an
    /// argument at all (`CallCommon::value`), which is why upstream's
    /// `ResponseWriter.Write` names no indices and checks everything.
    check_args: &'static [usize],
    /// `(argument index, "import/path.TypeName")`. The call only counts as a
    /// sink when every named argument's type implements (or, for a concrete
    /// type, equals) the named one. `fmt.Fprintf` is a sink when it writes to
    /// an `http.ResponseWriter` and not when it writes to `os.Stderr`, and no
    /// amount of taint on the *format* argument changes that.
    arg_type_guards: &'static [(usize, &'static str)],
}

impl Sink {
    /// A package-level function: `pkg.Method`.
    const fn func(pkg: &'static str, method: &'static str, check_args: &'static [usize]) -> Sink {
        Sink { pkg, receiver: "", method, pointer: false, check_args, arg_type_guards: &[] }
    }

    /// A method named by its receiver type: `(pkg.Receiver).Method`.
    const fn method(
        pkg: &'static str,
        receiver: &'static str,
        method: &'static str,
        check_args: &'static [usize],
    ) -> Sink {
        Sink { pkg, receiver, method, pointer: false, check_args, arg_type_guards: &[] }
    }

    /// The same, declared on `*T`: `(*pkg.Receiver).Method`.
    const fn ptr_method(
        pkg: &'static str,
        receiver: &'static str,
        method: &'static str,
        check_args: &'static [usize],
    ) -> Sink {
        Sink { pkg, receiver, method, pointer: true, check_args, arg_type_guards: &[] }
    }

    /// A package-level function that is only a sink when its arguments carry
    /// the named types.
    const fn guarded(
        pkg: &'static str,
        method: &'static str,
        check_args: &'static [usize],
        arg_type_guards: &'static [(usize, &'static str)],
    ) -> Sink {
        Sink { pkg, receiver: "", method, pointer: false, check_args, arg_type_guards }
    }
}

struct Sanitizer {
    pkg: &'static str,
    method: &'static str,
}

pub(crate) struct TaintRule {
    pub(crate) id: &'static str,
    what: &'static str,
    type_sources: &'static [TypeSource],
    func_sources: &'static [FuncSource],
    sinks: &'static [Sink],
    sanitizers: &'static [Sanitizer],
}

impl TaintRule {
    /// `pass.Reportf(pos, "%s: %s", rule.ID, what)` with gosec v2.30.0's
    /// `issueText`: the description, then `: ` and the matched sink's
    /// `formatSinkKey`, "so that two findings of one rule at different sinks
    /// do not share a message".
    fn message(&self, sink: &Sink) -> String {
        format!("{}: {}: {}", self.id, self.what, sink.key())
    }
}

impl Sink {
    /// gosec v2.30.0 `formatSinkKey`: `pkg.Method` for a function,
    /// `(pkg.Recv).Method` for a method, `(*pkg.Recv).Method` when the sink is
    /// declared on the pointer.
    fn key(&self) -> String {
        if self.receiver.is_empty() {
            return format!("{}.{}", self.pkg, self.method);
        }
        let star = if self.pointer { "*" } else { "" };
        format!("({star}{}.{}).{}", self.pkg, self.receiver, self.method)
    }
}

// ---------------------------------------------------------------------------
// The four configurations
// ---------------------------------------------------------------------------

/// `analyzers/commandinjection.go`. No sanitizers: gosec's own comment says
/// there is no stdlib one, because the fix is to stop building a shell string.
static G702: TaintRule = TaintRule {
    id: "G702",
    what: "Command injection via taint analysis",
    type_sources: &[
        TypeSource { pkg: "net/http", name: "Request" },
        TypeSource { pkg: "bufio", name: "Reader" },
        TypeSource { pkg: "bufio", name: "Scanner" },
    ],
    func_sources: &[
        FuncSource { pkg: "os", name: "Args" },
        FuncSource { pkg: "os", name: "Getenv" },
    ],
    // Detected at command *creation*, not execution, so one `exec.Command` that
    // is later `Run`, `Start`ed and `Wait`ed is one finding.
    sinks: &[
        Sink::func("os/exec", "Command", &[]),
        // gosec v2.30.0: `ctx` is arg 0 and is not a command, so only the name
        // (arg 1) and the argv slice (arg 2) are checked.
        Sink::func("os/exec", "CommandContext", &[1, 2]),
        Sink::func("os", "StartProcess", &[]),
        Sink::func("syscall", "Exec", &[]),
        Sink::func("syscall", "ForkExec", &[]),
        Sink::func("syscall", "StartProcess", &[]),
    ],
    sanitizers: &[],
};

/// `analyzers/pathtraversal.go`. `os.ReadFile` is a source *and* a sink.
static G703: TaintRule = TaintRule {
    id: "G703",
    what: "Path traversal via taint analysis",
    type_sources: &[
        TypeSource { pkg: "net/http", name: "Request" },
        TypeSource { pkg: "net/url", name: "URL" },
        TypeSource { pkg: "bufio", name: "Reader" },
        TypeSource { pkg: "bufio", name: "Scanner" },
    ],
    func_sources: &[
        FuncSource { pkg: "os", name: "Args" },
        FuncSource { pkg: "os", name: "Getenv" },
        FuncSource { pkg: "os", name: "ReadFile" },
    ],
    sinks: &[
        Sink::func("os", "Open", &[]),
        Sink::func("os", "OpenFile", &[]),
        Sink::func("os", "Create", &[]),
        Sink::func("os", "ReadFile", &[]),
        Sink::func("os", "WriteFile", &[]),
        Sink::func("os", "Remove", &[]),
        Sink::func("os", "RemoveAll", &[]),
        Sink::func("os", "Rename", &[]),
        Sink::func("os", "Mkdir", &[]),
        Sink::func("os", "MkdirAll", &[]),
        Sink::func("os", "Stat", &[]),
        Sink::func("os", "Lstat", &[]),
        Sink::func("os", "Chmod", &[]),
        Sink::func("os", "Chown", &[]),
        Sink::func("io/ioutil", "ReadFile", &[]),
        Sink::func("io/ioutil", "WriteFile", &[]),
        Sink::func("io/ioutil", "ReadDir", &[]),
        Sink::func("path/filepath", "Walk", &[]),
        Sink::func("path/filepath", "WalkDir", &[]),
        // Only the path: arg 1 is the *http.Request that made the parameter
        // tainted in the first place, and checking it would fire on every
        // handler that serves a constant file.
        Sink::func("net/http", "ServeFile", &[2]),
        Sink::func("net/http", "ServeFileFS", &[3]),
    ],
    sanitizers: &[
        // gosec v2.29.0 dropped `Clean`, `filepath.Abs` and `url.PathEscape`:
        // Clean evaluates `..` instead of rejecting it (gosec#1721).
        Sanitizer { pkg: "path/filepath", method: "Base" },
        Sanitizer { pkg: "path/filepath", method: "Rel" },
        Sanitizer { pkg: "path", method: "Base" },
        Sanitizer { pkg: "strconv", method: "Atoi" },
        Sanitizer { pkg: "strconv", method: "ParseInt" },
        Sanitizer { pkg: "strconv", method: "ParseUint" },
        Sanitizer { pkg: "strconv", method: "ParseFloat" },
        Sanitizer { pkg: "strconv", method: "ParseBool" },
    ],
};

/// `analyzers/loginjection.go`.
static G706: TaintRule = TaintRule {
    id: "G706",
    what: "Log injection via taint analysis",
    type_sources: &[
        TypeSource { pkg: "net/http", name: "Request" },
        TypeSource { pkg: "net/url", name: "URL" },
        TypeSource { pkg: "bufio", name: "Reader" },
        TypeSource { pkg: "bufio", name: "Scanner" },
    ],
    func_sources: &[
        FuncSource { pkg: "os", name: "Args" },
        FuncSource { pkg: "os", name: "Getenv" },
    ],
    sinks: &[
        Sink::func("log", "Print", &[]),
        Sink::func("log", "Printf", &[]),
        Sink::func("log", "Println", &[]),
        Sink::func("log", "Fatal", &[]),
        Sink::func("log", "Fatalf", &[]),
        Sink::func("log", "Fatalln", &[]),
        Sink::func("log", "Panic", &[]),
        Sink::func("log", "Panicf", &[]),
        Sink::func("log", "Panicln", &[]),
        // `func Warn(msg string, args ...any)`: both handlers escape the
        // attribute *values*, and only `msg` reaches the output verbatim. So
        // `slog.Warn("static", "path", tainted)` is silent and
        // `slog.Warn(tainted)` is not.
        Sink::func("log/slog", "Info", &[0]),
        Sink::func("log/slog", "Warn", &[0]),
        Sink::func("log/slog", "Error", &[0]),
        Sink::func("log/slog", "Debug", &[0]),
        // gosec v2.30.0: the same `msg`, after `ctx` (and `level`).
        Sink::func("log/slog", "InfoContext", &[1]),
        Sink::func("log/slog", "WarnContext", &[1]),
        Sink::func("log/slog", "ErrorContext", &[1]),
        Sink::func("log/slog", "DebugContext", &[1]),
        Sink::func("log/slog", "Log", &[2]),
        Sink::func("log/slog", "LogAttrs", &[2]),
        // The `(*slog.Logger)` methods, called statically, so the receiver is
        // args[0] and every index above shifts by one.
        Sink::ptr_method("log/slog", "Logger", "Info", &[1]),
        Sink::ptr_method("log/slog", "Logger", "Warn", &[1]),
        Sink::ptr_method("log/slog", "Logger", "Error", &[1]),
        Sink::ptr_method("log/slog", "Logger", "Debug", &[1]),
        Sink::ptr_method("log/slog", "Logger", "InfoContext", &[2]),
        Sink::ptr_method("log/slog", "Logger", "WarnContext", &[2]),
        Sink::ptr_method("log/slog", "Logger", "ErrorContext", &[2]),
        Sink::ptr_method("log/slog", "Logger", "DebugContext", &[2]),
        Sink::ptr_method("log/slog", "Logger", "Log", &[3]),
        Sink::ptr_method("log/slog", "Logger", "LogAttrs", &[3]),
    ],
    sanitizers: &[
        Sanitizer { pkg: "strings", method: "ReplaceAll" },
        Sanitizer { pkg: "strconv", method: "Quote" },
        Sanitizer { pkg: "net/url", method: "QueryEscape" },
        Sanitizer { pkg: "encoding/json", method: "Marshal" },
        Sanitizer { pkg: "encoding/json", method: "MarshalIndent" },
        Sanitizer { pkg: "strconv", method: "Atoi" },
        Sanitizer { pkg: "strconv", method: "Itoa" },
        Sanitizer { pkg: "strconv", method: "ParseInt" },
        Sanitizer { pkg: "strconv", method: "ParseUint" },
        Sanitizer { pkg: "strconv", method: "ParseFloat" },
        Sanitizer { pkg: "strconv", method: "FormatInt" },
        Sanitizer { pkg: "strconv", method: "FormatFloat" },
    ],
};

/// `analyzers/openredirect.go`.
static G710: TaintRule = TaintRule {
    id: "G710",
    what: "Open redirect via taint analysis",
    type_sources: &[
        TypeSource { pkg: "net/http", name: "Request" },
        TypeSource { pkg: "net/url", name: "URL" },
        TypeSource { pkg: "net/url", name: "Values" },
    ],
    func_sources: &[],
    // `http.Redirect(w, r, url, code)`: only the redirect target.
    sinks: &[Sink::func("net/http", "Redirect", &[2])],
    sanitizers: &[
        Sanitizer { pkg: "net/url", method: "PathEscape" },
        Sanitizer { pkg: "net/url", method: "QueryEscape" },
        Sanitizer { pkg: "strconv", method: "Atoi" },
        Sanitizer { pkg: "strconv", method: "Itoa" },
        Sanitizer { pkg: "strconv", method: "ParseInt" },
        Sanitizer { pkg: "strconv", method: "ParseUint" },
        Sanitizer { pkg: "strconv", method: "FormatInt" },
        Sanitizer { pkg: "strconv", method: "FormatUint" },
    ],
};

/// `analyzers/xss.go`. The first rule here whose sinks are not all plain
/// package functions, and the reason `Sink` grew a receiver and type guards.
///
/// Two shapes upstream needs and the other four rules never did:
///
/// - `(net/http.ResponseWriter).Write` — a method on an **interface**, so the
///   call is an SSA invoke with no static callee. The receiver scopes it
///   completely; nothing else is required.
/// - `fmt.Fprint*` / `io.WriteString` — package functions that are only sinks
///   when they write *to* an HTTP response. Writing to `os.Stderr` or a
///   `bytes.Buffer` is not XSS however tainted the text is, and without the
///   guard this rule would fire on most logging in a web server.
///
/// `CheckArgs: 1..=10` on the `fmt` sinks is upstream's literal list: argument
/// 0 is the writer (already spoken for by the guard) and the rest are format
/// and data. guff passes variadic arguments individually rather than packing
/// them into a slice, so those indices line up here the same way.
/// `analyzers/ssrf.go`. The only rule whose sinks include **methods on a
/// pointer receiver** (`(*http.Client).Do` and friends): the request object
/// carries the taint, so the argument checked is the request, not a URL string.
///
/// No sanitizers. Upstream says why in the config itself — nothing in the
/// standard library restricts which host a URL may name, `url.Parse` included,
/// so an allowlist is the only real sanitizer and it is always custom code.
///
/// `net/url.URL` is **not** a source type here (it is for G703): a `*url.URL`
/// parameter is not by itself external input.
static G704: TaintRule = TaintRule {
    id: "G704",
    what: "SSRF via taint analysis",
    type_sources: &[
        TypeSource { pkg: "net/http", name: "Request" },
        TypeSource { pkg: "bufio", name: "Reader" },
        TypeSource { pkg: "bufio", name: "Scanner" },
    ],
    func_sources: &[
        FuncSource { pkg: "os", name: "Args" },
        FuncSource { pkg: "os", name: "Getenv" },
    ],
    sinks: &[
        // The URL is the first data argument.
        Sink::func("net/http", "Get", &[0]),
        Sink::func("net/http", "Post", &[0]),
        Sink::func("net/http", "Head", &[0]),
        Sink::func("net/http", "PostForm", &[0]),
        // NewRequest(method, url, body) and NewRequestWithContext(ctx, method,
        // url, body): the URL only, so a tainted *method* string is not a
        // finding here — it becomes one at the `Do` that sends the request.
        Sink::func("net/http", "NewRequest", &[1]),
        Sink::func("net/http", "NewRequestWithContext", &[2]),
        // Receiver at index 0, request at 1.
        Sink::ptr_method("net/http", "Client", "Do", &[1]),
        Sink::ptr_method("net/http", "Client", "Get", &[1]),
        Sink::ptr_method("net/http", "Client", "Post", &[1]),
        Sink::ptr_method("net/http", "Client", "Head", &[1]),
        // Dial(network, address) — the address.
        Sink::func("net", "Dial", &[1]),
        Sink::func("net", "DialTimeout", &[1]),
        Sink::func("net", "LookupHost", &[0]),
        Sink::func("net/http/httputil", "NewSingleHostReverseProxy", &[0]),
    ],
    sanitizers: &[],
};

static G705: TaintRule = TaintRule {
    id: "G705",
    what: "XSS via taint analysis",
    type_sources: &[
        TypeSource { pkg: "net/http", name: "Request" },
        TypeSource { pkg: "net/url", name: "Values" },
        TypeSource { pkg: "bufio", name: "Reader" },
        TypeSource { pkg: "bufio", name: "Scanner" },
    ],
    func_sources: &[FuncSource { pkg: "os", name: "Args" }],
    sinks: &[
        Sink::method("net/http", "ResponseWriter", "Write", &[]),
        Sink::guarded("fmt", "Fprintf", FMT_DATA_ARGS, RESPONSE_WRITER_ARG0),
        Sink::guarded("fmt", "Fprint", FMT_DATA_ARGS, RESPONSE_WRITER_ARG0),
        Sink::guarded("fmt", "Fprintln", FMT_DATA_ARGS, RESPONSE_WRITER_ARG0),
        Sink::guarded("io", "WriteString", &[1], RESPONSE_WRITER_ARG0),
        // Conversions that hand a string to html/template as already-safe
        // markup: the whole point of the type is to skip escaping.
        Sink::func("html/template", "HTML", &[]),
        Sink::func("html/template", "HTMLAttr", &[]),
        Sink::func("html/template", "JS", &[]),
        Sink::func("html/template", "CSS", &[]),
    ],
    sanitizers: &[
        Sanitizer { pkg: "html", method: "EscapeString" },
        Sanitizer { pkg: "html/template", method: "HTMLEscapeString" },
        Sanitizer { pkg: "html/template", method: "JSEscapeString" },
        Sanitizer { pkg: "html/template", method: "URLQueryEscaper" },
        Sanitizer { pkg: "net/url", method: "QueryEscape" },
        Sanitizer { pkg: "net/url", method: "PathEscape" },
        // JSON is structurally safe and is not served as text/html.
        Sanitizer { pkg: "encoding/json", method: "Marshal" },
        Sanitizer { pkg: "encoding/json", method: "MarshalIndent" },
        // A number cannot carry a payload.
        Sanitizer { pkg: "strconv", method: "Atoi" },
        Sanitizer { pkg: "strconv", method: "Itoa" },
        Sanitizer { pkg: "strconv", method: "ParseInt" },
        Sanitizer { pkg: "strconv", method: "ParseUint" },
        Sanitizer { pkg: "strconv", method: "ParseFloat" },
        Sanitizer { pkg: "strconv", method: "FormatInt" },
        Sanitizer { pkg: "strconv", method: "FormatUint" },
        Sanitizer { pkg: "strconv", method: "FormatFloat" },
    ],
};

/// `CheckArgs: []int{1,…,10}` — upstream writes the list out rather than
/// saying "everything but argument 0", and out-of-range indices are skipped.
static FMT_DATA_ARGS: &[usize] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

/// `ArgTypeGuards: map[int]string{0: "net/http.ResponseWriter"}`.
static RESPONSE_WRITER_ARG0: &[(usize, &str)] = &[(0, "net/http.ResponseWriter")];

/// `analyzers/form_parsing_limits.go`. The smallest of the six: one source,
/// one sink, no sanitizers.
///
/// `ParseMultipartForm` alone, and the comment upstream puts on that says why —
/// `ParseForm`, `FormValue` and `PostFormValue` already cap the body at 10 MiB
/// inside the standard library, while `ParseMultipartForm`'s `maxMemory`
/// argument bounds only the in-memory part.
///
/// `CheckArgs: [0]` is the **receiver**: for a static method call go/ssa passes
/// it as argument 0, so this rule asks one question — did this `*http.Request`
/// come from outside? Nothing about the argument matters, which is also why
/// `http.MaxBytesReader` does not make it silent: the engine tracks the request
/// parameter, not the body field. Upstream's own sample records that (it says
/// to use `#nosec G120`), and authelia writes exactly that suppression.
static G120: TaintRule = TaintRule {
    id: "G120",
    what: "Unbounded form parsing in HTTP handlers can cause memory exhaustion",
    type_sources: &[TypeSource { pkg: "net/http", name: "Request" }],
    func_sources: &[],
    sinks: &[Sink::ptr_method("net/http", "Request", "ParseMultipartForm", &[0])],
    sanitizers: &[],
};

pub(crate) static TAINT_RULES: &[&TaintRule] =
    &[&G120, &G702, &G703, &G704, &G705, &G706, &G710];

// ---------------------------------------------------------------------------
// Call graph
// ---------------------------------------------------------------------------

/// Incoming edges per function: who calls it, and from which instruction.
///
/// `cha.CallGraph` restricted to the functions that have bodies, which under
/// `buildssa` is exactly this package.
struct CallGraph {
    /// `cg.Nodes`: a function absent here has no node at all, which upstream
    /// spells `node == nil` and treats very differently from "a node with no
    /// callers" for a parameter that is not of a source type.
    nodes: HashSet<FuncId>,
    in_edges: HashMap<FuncId, Vec<(FuncId, InstrId)>>,
}

impl CallGraph {
    fn build(prog: &mut Program, nodes: HashSet<FuncId>) -> Self {
        let funcs: Vec<FuncId> = {
            let mut v: Vec<FuncId> = nodes.iter().copied().collect();
            // Iteration order must not decide which caller edge is examined
            // first once `maxCallerEdges` truncates the list. Names are not
            // unique — two types' methods share one, and so do a function's
            // literals — so creation order breaks the tie. Compared as a
            // number: leaving a function out of the walk must not reorder the
            // rest, and "10" sorts before "9".
            v.sort_unstable_by(|a, b| {
                let name = |f: &FuncId| prog.functions.get(*f).name.as_str();
                name(a).cmp(name(b)).then_with(|| a.index().cmp(&b.index()))
            });
            v
        };
        Self::build_over(prog, &funcs, nodes)
    }

    fn build_over(prog: &mut Program, funcs: &[FuncId], nodes: HashSet<FuncId>) -> Self {
        let invoked = InvokedMethods::resolve(prog, funcs);
        let prog: &Program = prog;
        // `funcsBySig`: CHA's answer for a call through a func value is every
        // *address-taken* bare function with that signature. Restricting to
        // functions the node set already holds is the same restriction upstream
        // gets from iterating `allFuncs`.
        let mut by_signature: HashMap<String, Vec<FuncId>> = HashMap::new();
        for &fid in funcs {
            let f = prog.functions.get(fid);
            if func_recv_type(prog, f).is_some() {
                continue; // reached by static calls and `invoked`
            }
            if let Some(key) = f.signature.and_then(|sig| signature_key(prog, sig)) {
                by_signature.entry(key).or_default().push(fid);
            }
        }

        let mut in_edges: HashMap<FuncId, Vec<(FuncId, InstrId)>> = HashMap::new();
        for &caller in funcs {
            let f = prog.functions.get(caller);
            if f.blocks.is_empty() {
                continue;
            }
            for (_, block) in f.live_blocks() {
                for &iid in &block.instrs {
                    let Some(common) = call_common(f.instrs.get(iid)) else {
                        continue;
                    };
                    if let Some(callee) = callee_or_closure(f, common) {
                        in_edges.entry(callee).or_default().push((caller, iid));
                        continue;
                    }
                    if let Some(method) = common.method {
                        let iface = invoked_interface(prog, f, common);
                        for &callee in invoked.callees(iface, method) {
                            in_edges.entry(callee).or_default().push((caller, iid));
                        }
                        continue;
                    }
                    // A call through a func-typed value. `*ssa.Builtin` is not
                    // one — upstream excludes it explicitly.
                    if matches!(common.value, Value::Builtin(_)) {
                        continue;
                    }
                    // The *underlying* signature. `CallCommon.Signature()` is
                    // `CoreType(c.Value.Type())`, so a call through a value of
                    // a **named** func type (`type handler func(…)`) is keyed
                    // by the same signature as the functions assigned to it.
                    // Keyed by the named type instead, `signature_key` sees a
                    // `Named` and answers `None`: the call gets no callees at
                    // all, and every function only ever reached through such a
                    // variable looks like an entry point. authelia dispatches
                    // its nine OAuth2 consent handlers through one
                    // `handlerAuthorizationConsent` variable, and three of them
                    // then auto-tainted their `issuer *url.URL` parameter.
                    let value_sig =
                        value_type_of(prog, f, common.value).underlying(&prog.type_arena);
                    let Some(key) = signature_key(prog, value_sig) else {
                        continue;
                    };
                    for &callee in by_signature.get(&key).into_iter().flatten() {
                        in_edges.entry(callee).or_default().push((caller, iid));
                    }
                }
            }
        }
        CallGraph { nodes, in_edges }
    }

    fn callers(&self, fid: FuncId) -> &[(FuncId, InstrId)] {
        self.in_edges.get(&fid).map(Vec::as_slice).unwrap_or(&[])
    }

    fn has_node(&self, fid: FuncId) -> bool {
        self.nodes.contains(&fid)
    }
}

/// `(*types.Func).Id()`: an unexported name is only the same method inside the
/// package that declares it.
fn method_id(prog: &Program, m: ObjectId) -> (Option<guff_types::PackageId>, &str) {
    let name = m.name(&prog.object_arena);
    let exported = name.chars().next().is_some_and(char::is_uppercase);
    let pkg = if exported { None } else { m.pkg(&prog.object_arena) };
    (pkg, name)
}

/// `call.Value.Type().Underlying()` of an interface invoke.
fn invoked_interface(prog: &Program, f: &Function, common: &CallCommon) -> TypeId {
    value_type_of(prog, f, common.value).underlying(&prog.type_arena)
}

/// chautil's `methodsMemo`: for each abstract method `I.m` that is called, the
/// concrete methods `C.m` of the types `C` that implement `I`.
///
/// The name alone is not enough. nats-server has a dozen unrelated `Stop`,
/// `Name` and `Store` methods, and an edge to the wrong one hands its
/// parameters a tainted argument no caller passes — or gives an entry point a
/// caller, and takes its source-typed parameters' taint away.
struct InvokedMethods {
    by_iface: HashMap<(TypeId, ObjectId), Vec<FuncId>>,
}

impl InvokedMethods {
    fn resolve(prog: &mut Program, funcs: &[FuncId]) -> Self {
        // `methodsByID`, and the abstract methods the program calls. Collected
        // up front because `types.Implements` computes type sets in place.
        let mut wanted: Vec<(TypeId, ObjectId, Vec<(FuncId, TypeId)>)> = Vec::new();
        {
            let prog: &Program = prog;
            let mut by_id: HashMap<_, Vec<(FuncId, TypeId)>> = HashMap::new();
            for &fid in funcs {
                let f = prog.functions.get(fid);
                let (Some(recv), Some(obj)) = (func_recv_type(prog, f), f.object) else {
                    continue;
                };
                by_id.entry(method_id(prog, obj)).or_default().push((fid, recv));
            }
            let mut seen = HashSet::new();
            for &caller in funcs {
                let f = prog.functions.get(caller);
                for (_, block) in f.live_blocks() {
                    for &iid in &block.instrs {
                        let Some(common) = call_common(f.instrs.get(iid)) else {
                            continue;
                        };
                        let Some(method) = common.method else { continue };
                        let iface = invoked_interface(prog, f, common);
                        if !seen.insert((iface, method)) {
                            continue;
                        }
                        if let Some(c) = by_id.get(&method_id(prog, method)) {
                            wanted.push((iface, method, c.clone()));
                        }
                    }
                }
            }
        }
        let mut implements: HashMap<(TypeId, TypeId), bool> = HashMap::new();
        let mut by_iface = HashMap::new();
        for (iface, method, candidates) in wanted {
            let callees = candidates
                .into_iter()
                .filter(|&(_, recv)| {
                    *implements.entry((recv, iface)).or_insert_with(|| {
                        api_implements(
                            &mut prog.type_arena,
                            &prog.object_arena,
                            &prog.package_arena,
                            recv,
                            iface,
                        )
                    })
                })
                .map(|(fid, _)| fid)
                .collect();
            by_iface.insert((iface, method), callees);
        }
        InvokedMethods { by_iface }
    }

    fn callees(&self, iface: TypeId, method: ObjectId) -> &[FuncId] {
        self.by_iface.get(&(iface, method)).map_or(&[], Vec::as_slice)
    }
}

/// `(*ssa.Function).String()` — `RelString(nil)`: every package and type is
/// qualified by its import path. The sort key `isParameterTainted` uses once a
/// function has more than `maxCallerEdges` callers.
fn func_string(prog: &Program, fid: FuncId) -> String {
    let fun = prog.functions.get(fid);
    // Anonymous: `parent$N`.
    if let Some(parent) = fun.parent {
        let p = func_string(prog, parent);
        if let Some(i) = prog.functions.get(parent).anon_funcs.iter().position(|&a| a == fid) {
            return format!("{}${}", p, i + 1);
        }
        return fun.name.clone();
    }
    let parena = &prog.package_arena;
    let qf = |pid: guff_types::PackageId, pa: &guff_types::PackageArena| -> String {
        pa.get(pid).path().to_string()
    };
    let rel_method = |recv: TypeId| {
        let t = guff_types::typestring::type_string(
            &prog.type_arena,
            &prog.object_arena,
            parena,
            recv,
            Some(&qf),
        );
        format!("({}).{}", t, fun.name)
    };
    // Method (declared or wrapper)?
    if let Some(sig) = fun.signature {
        if let Some(recv) = guff_types::signature::signature_recv(&prog.type_arena, sig) {
            if let Some(rt) = recv.typ(&prog.object_arena) {
                return rel_method(rt);
            }
        }
    }
    // Thunk?
    if let Some(m) = &fun.method {
        return rel_method(m.recv);
    }
    // Bound?
    if fun.freevars.len() == 1 && fun.name.ends_with("$bound") {
        if let Some((_, fv)) = fun.freevars.iter().next() {
            return rel_method(fv.typ);
        }
    }
    // Package-level function: always qualified (`from` is nil).
    let pkg = fun
        .pkg
        .or_else(|| fun.top_level_origin.and_then(|o| prog.functions.get(o).pkg));
    if let Some(p) = pkg {
        let tp = prog.packages.get(p).pkg;
        return format!("{}.{}", parena.get(tp).path(), fun.name);
    }
    fun.name.clone()
}

/// `(*ssa.CallCommon).StaticCallee()`, which also answers for a `MakeClosure`
/// called in the function that made it: a capturing literal, or the `$bound`
/// function of a method value. [`static_callee`] sees only the operand, and
/// guff's `MakeClosure` is an instruction of `caller`.
fn callee_or_closure(caller: &Function, common: &CallCommon) -> Option<FuncId> {
    if let (None, Value::Instr(iid)) = (common.method, common.value) {
        if let InstrData::MakeClosure(mc) = caller.instrs.get(iid) {
            return Some(mc.fn_);
        }
    }
    static_callee(common)
}

/// The `CallCommon` of any instruction that performs a call.
fn call_common(instr: &InstrData) -> Option<&CallCommon> {
    match instr {
        InstrData::Call(c) => Some(&c.call),
        InstrData::Go(g) => Some(&g.call),
        InstrData::Defer(d) => Some(&d.call),
        _ => None,
    }
}

/// A signature's identity, as `types.Identical` sees it: parameter and result
/// **types**, plus the variadic flag.
///
/// Not the type's own `String()`. Go prints a signature with its parameter
/// names (`func(path string) bool`), so `fileExists`'s own type and the type of
/// the `fileExists func(string) bool` parameter it is passed to render
/// differently while being identical — and every dynamic-call edge through a
/// named parameter would be lost. `types.Identical` ignores names;
/// `typeutil.Map`, which is what CHA keys `funcsBySig` on, uses it.
///
/// The component *types* are still compared by rendering: identical types
/// always render identically, and `identical` wants `&mut TypeArena` (an
/// interface's type set is computed on first use) while this walk holds
/// `&Program` — the same trade `gosec_g118::TypeClasses` makes.
fn signature_key(prog: &Program, sig: TypeId) -> Option<String> {
    let TypeData::Signature(s) = prog.type_arena.get(sig) else {
        return None;
    };
    if s.recv().is_some() {
        return None;
    }
    let mut key = String::from("func(");
    for tuple in [s.params(), s.results()].into_iter() {
        if let Some(tuple) = tuple {
            let n = guff_types::tuple::tuple_len(&prog.type_arena, Some(tuple));
            for i in 0..n {
                let var = guff_types::tuple::tuple_at(&prog.type_arena, tuple, i);
                if let Some(t) = var.typ(&prog.object_arena) {
                    key.push_str(&render_type(
                        &prog.type_arena,
                        &prog.object_arena,
                        &prog.package_arena,
                        t,
                    ));
                }
                key.push(',');
            }
        }
        key.push_str(")(");
    }
    if s.variadic() {
        key.push_str("...");
    }
    Some(key)
}

fn func_recv_type(prog: &Program, func: &Function) -> Option<TypeId> {
    let sig = func.signature?;
    let TypeData::Signature(s) = prog.type_arena.get(sig) else {
        return None;
    };
    let recv = s.recv()?;
    recv.typ(&prog.object_arena)
}

// ---------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------

/// A value in the program: values are function-local handles, so the owning
/// function is part of the identity upstream gets for free from pointers.
type Site = (FuncId, Value);

/// One entry of go/ssa's `call.Call.Args`.
#[derive(PartialEq)]
enum Operand {
    Value(Value),
    /// The arguments go/ssa packs into a fresh array for a variadic parameter
    /// and passes as one `*ssa.Slice` (see [`Taint::variadic_tail_start`]).
    Packed(Vec<Value>),
}

struct Taint<'a> {
    prog: &'a Program,
    rule: &'a TaintRule,
    /// `None` on the first pass (see [`collect_taint`]).
    cg: Option<&'a CallGraph>,
    /// Set when a question came up that only the call graph can answer while
    /// `cg` is `None`; every answer given since is void.
    needs_graph: bool,
    /// `paramTaintCache`. Only `true` results are cached, exactly as upstream:
    /// a `false` may become `true` once a different caller is explored.
    param_cache: HashSet<(FuncId, usize)>,
    guards: Guards,
}

/// What the `ArgTypeGuards` test has worked out. It depends on neither the call
/// graph nor the caller, so the second pass of a rule takes over the first's.
#[derive(Default)]
struct Guards {
    /// Cloned on first use by the `ArgTypeGuards` test: `api_implements`
    /// memoizes type sets and so needs `&mut TypeArena`, while the SSA program
    /// is shared read-only. Only G705 declares guards, and only its `fmt` and
    /// `io` sinks reach the test, so most runs never pay for this.
    types: Option<guff_types::TypeArena>,
    /// `(argument type, required type path)` → satisfied. One `fmt.Fprintf`
    /// shape repeats across a package.
    cache: HashMap<(TypeId, &'static str), bool>,
    /// `lookup_named_type` walks the whole object arena, so its answer — one
    /// per *rule*, not one per call site — is kept. Without this the walk runs
    /// once per distinct writer type per package, and the arena is the whole
    /// program's.
    named_types: HashMap<&'static str, Option<TypeId>>,
}

/// A call that `isSinkCall` accepts, in the order `analyzeFunctionSinks`
/// reaches it.
type SinkCall = (FuncId, InstrId, &'static Sink);

/// Runs `rules` over `src_funcs`.
///
/// The call graph is by far the most expensive part — it needs
/// `ssautil.AllFunctions`, less the methods that cannot matter, and so the
/// method sets of many runtime types — and most packages have no use for it, so
/// it is built only when a rule asks:
///
/// * A rule with no sink call in the package has nothing to report. This is
///   upstream's own `hasSinkCalls` precheck.
/// * The graph is read in one place, [`Taint::is_parameter_tainted`]. A rule
///   is first run without one; if it never gets there, its answer cannot
///   depend on the graph and stands. If it does, the run is thrown away and
///   repeated with the graph.
pub(crate) fn collect_taint(
    prog: &mut Program,
    src_funcs: &[FuncId],
    rules: &[&'static TaintRule],
    pending: &mut Vec<(u32, u32, String)>,
) {
    let sinks = collect_sink_calls(prog, src_funcs, rules);
    let mut results: Vec<Result<Vec<(u32, u32, String)>, Guards>> = rules
        .iter()
        .zip(&sinks)
        .map(|(rule, calls)| Taint::new(prog, rule, None, Guards::default()).analyze_sinks(calls))
        .collect();
    if results.iter().any(Result::is_err) {
        // `cha.CallGraph`'s node set, which the engine also reads directly: a
        // method of an unexported type that is never boxed into an interface is
        // not in it, and so never learns taint from its callers.
        // Methods that neither have a body nor call into this package are left
        // out: the engine asks about the callers of functions with bodies only.
        let reachable =
            guff_ssa::ssautil::all_functions_reaching_source(prog).into_iter().collect();
        let cg = CallGraph::build(prog, reachable);
        for ((rule, calls), result) in rules.iter().zip(&sinks).zip(&mut results) {
            if let Err(guards) = result {
                let guards = std::mem::take(guards);
                *result = Taint::new(prog, rule, Some(&cg), guards).analyze_sinks(calls);
            }
        }
    }
    // Rule by rule, as upstream's analyzers run.
    pending.extend(results.into_iter().flatten().flatten());
}

/// The sink calls of each rule, by one walk over the package.
fn collect_sink_calls(
    prog: &Program,
    src_funcs: &[FuncId],
    rules: &[&'static TaintRule],
) -> Vec<Vec<SinkCall>> {
    let mut out: Vec<Vec<SinkCall>> = rules.iter().map(|_| Vec::new()).collect();
    if rules.is_empty() {
        return out;
    }
    for &fid in src_funcs {
        let func = prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                // `analyzeFunctionSinks` looks at `*ssa.Call` only: a `go` or
                // `defer` of a sink is not one.
                let InstrData::Call(call) = func.instrs.get(iid) else {
                    continue;
                };
                let Some(callee) = CalleeName::of(prog, func, &call.call) else {
                    continue;
                };
                for (rule, calls) in rules.iter().zip(&mut out) {
                    if let Some(sink) = callee.sink_of(rule) {
                        calls.push((fid, iid, sink));
                    }
                }
            }
        }
    }
    out
}

/// What `isSinkCall` compares with a sink's key.
struct CalleeName<'a> {
    pkg: &'a str,
    method: &'a str,
    /// `(type name, is pointer)` of the receiver. The flag is `None` for an
    /// interface method: upstream does not consult it there, an interface
    /// method having no pointer-ness to compare against.
    recv: Option<(&'a str, Option<bool>)>,
}

impl<'a> CalleeName<'a> {
    /// Upstream tries the invoke branch first because an interface method call
    /// has **no static callee** — `(net/http.ResponseWriter).Write` is only
    /// reachable this way. The receiver is `CallCommon::value`, not an
    /// argument.
    fn of(prog: &'a Program, caller: &Function, common: &CallCommon) -> Option<Self> {
        if let Some(m) = common.method {
            let (pkg, recv) = named_of(prog, value_type_of(prog, caller, common.value))?;
            return Some(CalleeName {
                pkg,
                method: m.name(&prog.object_arena),
                recv: Some((recv, None)),
            });
        }
        let f = non_synthetic_callee(prog, common)?;
        let obj = f.object?;
        let pkg = obj.pkg(&prog.object_arena)?;
        let recv = func_recv_type(prog, f).and_then(|rt| {
            let is_ptr = matches!(
                prog.type_arena
                    .get(guff_types::alias::unalias_readonly(&prog.type_arena, rt)),
                TypeData::Pointer(_)
            );
            named_of(prog, rt).map(|(_, name)| (name, Some(is_ptr)))
        });
        Some(CalleeName {
            pkg: prog.package_arena.get(pkg).path(),
            method: obj.name(&prog.object_arena),
            recv,
        })
    }

    /// `isSinkCall`. A package-level sink requires a callee with no receiver,
    /// and vice versa: `os.Open` must not match a method someone named `Open`.
    fn sink_of(&self, rule: &TaintRule) -> Option<&'static Sink> {
        rule.sinks.iter().find(|s| {
            s.method == self.method
                && s.pkg == self.pkg
                && match self.recv {
                    None => s.receiver.is_empty(),
                    Some((name, ptr)) => {
                        !s.receiver.is_empty()
                            && s.receiver == name
                            && ptr.is_none_or(|p| s.pointer == p)
                    }
                }
        })
    }
}

/// The static callee, unless it is a synthetic wrapper. Upstream reads the
/// package from `callee.Pkg`, which go/ssa leaves nil on thunks
/// (`(*slog.Logger).InfoContext(l, ctx, msg)`), bound-method closures and
/// promotion wrappers, so none of them is ever a sink, sanitizer or source.
/// guff's wrappers carry the method's object, and a thunk's signature has
/// no receiver — matching it would hit the *package* function of the same
/// name (`slog.InfoContext`) with every argument shifted by one.
fn non_synthetic_callee<'a>(prog: &'a Program, common: &CallCommon) -> Option<&'a Function> {
    // A closure is never one: a literal has no object, a bound method no `Pkg`.
    let f = prog.functions.get(static_callee(common)?);
    if matches!(f.build_strategy, BuildStrategy::Wrapper | BuildStrategy::Bound) {
        return None;
    }
    Some(f)
}

/// The `(package path, type name)` of a named type, peeling pointers — the
/// half of [`Taint::is_source_type`] that the sink tables also need.
fn named_of(prog: &Program, t: TypeId) -> Option<(&str, &str)> {
    let mut t = guff_types::alias::unalias_readonly(&prog.type_arena, t);
    let mut hops = 0;
    while let TypeData::Pointer(ptr) = prog.type_arena.get(t) {
        t = guff_types::alias::unalias_readonly(&prog.type_arena, ptr.elem());
        hops += 1;
        if hops > 8 {
            return None;
        }
    }
    let TypeData::Named(n) = prog.type_arena.get(t) else {
        return None;
    };
    let obj = n.obj();
    let pkg = obj.pkg(&prog.object_arena)?;
    Some((
        prog.package_arena.get(pkg).path(),
        obj.name(&prog.object_arena),
    ))
}

impl<'a> Taint<'a> {
    fn new(
        prog: &'a Program,
        rule: &'a TaintRule,
        cg: Option<&'a CallGraph>,
        guards: Guards,
    ) -> Self {
        Taint {
            prog,
            rule,
            cg,
            needs_graph: false,
            param_cache: HashSet::new(),
            guards,
        }
    }
}

impl Taint<'_> {
    fn func(&self, fid: FuncId) -> &Function {
        self.prog.functions.get(fid)
    }

    /// `analyzeFunctionSinks` over the rule's sink calls, or `Err` if the
    /// answer needs a call graph this run does not have.
    fn analyze_sinks(
        mut self,
        calls: &[SinkCall],
    ) -> Result<Vec<(u32, u32, String)>, Guards> {
        let mut found = Vec::new();
        for &(fid, iid, sink) in calls {
            let func = self.func(fid);
            // `SinkPos: call.Pos()` on an `*ssa.Call`, which go/ssa sets to the
            // CallExpr's Lparen — not to the callee.
            let pos = func.pos(iid);
            let InstrData::Call(call) = func.instrs.get(iid) else {
                continue;
            };
            let (all_args, operands) = (call.call.args.clone(), self.operands(fid, &call.call));
            // `guardsSatisfied` runs before the argument selection, not after:
            // a guarded sink whose writer is `os.Stderr` is not a sink at all,
            // however tainted the rest of the call is.
            if !self.guards_satisfied(fid, sink, &all_args) {
                continue;
            }
            // `CheckArgs` indexes go/ssa's operands, so `exec.CommandContext`'s
            // argv (arg 2) stands for the whole variadic tail.
            let hit = if sink.check_args.is_empty() {
                operands
                    .iter()
                    .any(|arg| self.is_operand_tainted(arg, fid, &mut HashSet::new(), 0))
            } else {
                sink.check_args
                    .iter()
                    .filter_map(|&i| operands.get(i))
                    .any(|arg| self.is_operand_tainted(arg, fid, &mut HashSet::new(), 0))
            };
            if self.needs_graph {
                return Err(self.guards);
            }
            if hit && pos.is_valid() {
                found.push((pos.0 as u32, pos.0 as u32, self.rule.message(sink)));
            }
        }
        Ok(found)
    }

    // -- configuration lookups ---------------------------------------------

    /// `(package path, name, has receiver)` of a call's static callee.
    fn callee_of(&self, common: &CallCommon) -> Option<(String, String, bool)> {
        let f = non_synthetic_callee(self.prog, common)?;
        let obj = f.object?;
        let pkg = obj.pkg(&self.prog.object_arena)?;
        Some((
            self.prog.package_arena.get(pkg).path().to_string(),
            obj.name(&self.prog.object_arena).to_string(),
            func_recv_type(self.prog, f).is_some(),
        ))
    }

    /// `guardsSatisfied`. An empty guard list always passes.
    ///
    /// The argument type is resolved back through implicit interface
    /// conversions first: by the time `fmt.Fprintf(w, …)` is built, an
    /// `http.ResponseWriter` has been widened to the `io.Writer` the parameter
    /// declares, and asking whether *that* implements `http.ResponseWriter`
    /// answers no for every call. `resolveOriginalType` is what makes the guard
    /// mean "what the caller passed" rather than "what the callee accepts".
    fn guards_satisfied(&mut self, fid: FuncId, sink: &Sink, args: &[Value]) -> bool {
        if sink.arg_type_guards.is_empty() {
            return true;
        }
        for &(idx, want) in sink.arg_type_guards {
            let Some(&arg) = args.get(idx) else {
                return false;
            };
            let actual = self.resolve_original_type(fid, arg);
            if let Some(&ok) = self.guards.cache.get(&(actual, want)) {
                if !ok {
                    return false;
                }
                continue;
            }
            let Some(required) = self.lookup_named_type(want) else {
                // The program never loaded the type, so the guard cannot be
                // satisfied — upstream returns false rather than skipping it.
                return false;
            };
            let is_iface = matches!(
                self.prog
                    .type_arena
                    .get(required.underlying(&self.prog.type_arena)),
                TypeData::Interface(_)
            );
            let ok = if is_iface {
                // "or `*T` implements it" is upstream's, and it matters: a
                // handler holding a value receiver still writes through a
                // pointer method set.
                let types = self
                    .guards
                    .types
                    .get_or_insert_with(|| self.prog.type_arena.clone());
                api_implements(types, &self.prog.object_arena, &self.prog.package_arena, actual, required)
                    || {
                        let ptr = new_pointer(types, actual);
                        api_implements(
                            types,
                            &self.prog.object_arena,
                            &self.prog.package_arena,
                            ptr,
                            required,
                        )
                    }
            } else {
                actual == required
            };
            self.guards.cache.insert((actual, want), ok);
            if !ok {
                return false;
            }
        }
        true
    }

    /// `resolveOriginalType`: walk back through the interface conversions guff
    /// emits so the guard sees the concrete type the caller had.
    fn resolve_original_type(&self, fid: FuncId, v: Value) -> TypeId {
        let func = self.func(fid);
        let mut v = v;
        for _ in 0..8 {
            let Value::Instr(iid) = v else { break };
            match func.instrs.get(iid) {
                InstrData::ChangeInterface(ci) => v = ci.x,
                InstrData::MakeInterface(mi) => return value_type_of(self.prog, func, mi.x),
                _ => break,
            }
        }
        value_type_of(self.prog, func, v)
    }

    /// `lookupNamedType`: `"net/http.ResponseWriter"` → the type. Upstream
    /// walks `prog.AllPackages()` and looks the name up in each package scope;
    /// the SSA program here carries no scopes, so the equivalent walk is over
    /// the type-name objects.
    fn lookup_named_type(&mut self, path: &'static str) -> Option<TypeId> {
        if let Some(&hit) = self.guards.named_types.get(path) {
            return hit;
        }
        let found = self.lookup_named_type_uncached(path);
        self.guards.named_types.insert(path, found);
        found
    }

    fn lookup_named_type_uncached(&self, path: &str) -> Option<TypeId> {
        let (pkg_path, name) = path.rsplit_once('.')?;
        for id in self.prog.object_arena.ids() {
            if !matches!(self.prog.object_arena.get(id), ObjectData::TypeName(_)) {
                continue;
            }
            if id.name(&self.prog.object_arena) != name {
                continue;
            }
            let Some(pkg) = id.pkg(&self.prog.object_arena) else {
                continue;
            };
            if self.prog.package_arena.get(pkg).path() == pkg_path {
                return id.typ(&self.prog.object_arena);
            }
        }
        None
    }

    fn is_sanitizer_call(&self, common: &CallCommon) -> bool {
        if self.rule.sanitizers.is_empty() {
            return false;
        }
        let Some((pkg, name, has_recv)) = self.callee_of(common) else {
            return false;
        };
        if has_recv {
            return false;
        }
        self.rule
            .sanitizers
            .iter()
            .any(|s| s.pkg == pkg && s.method == name)
    }

    fn is_source_func_call(&self, common: &CallCommon) -> bool {
        let Some((pkg, name, _)) = self.callee_of(common) else {
            return false;
        };
        self.rule
            .func_sources
            .iter()
            .any(|s| s.pkg == pkg && s.name == name)
    }

    /// `isSourceType`. Upstream matches the rendered type against the source
    /// keys and then, for a named type, tries both `pkg.Name` and `*pkg.Name` —
    /// so the `Pointer` flag in the table never actually excludes anything, and
    /// this is the same test done structurally.
    fn is_source_type(&self, t: TypeId) -> bool {
        let mut t = guff_types::alias::unalias_readonly(&self.prog.type_arena, t);
        let mut hops = 0;
        while let TypeData::Pointer(ptr) = self.prog.type_arena.get(t) {
            t = guff_types::alias::unalias_readonly(&self.prog.type_arena, ptr.elem());
            hops += 1;
            if hops > 8 {
                return false;
            }
        }
        let TypeData::Named(n) = self.prog.type_arena.get(t) else {
            return false;
        };
        let obj = n.obj();
        let name = obj.name(&self.prog.object_arena);
        let Some(pkg) = obj.pkg(&self.prog.object_arena) else {
            return false;
        };
        let path = self.prog.package_arena.get(pkg).path();
        self.rule
            .type_sources
            .iter()
            .any(|s| s.name == name && s.pkg == path)
    }

    /// `isContextType`: a tainted `context.Context` argument does not carry
    /// user data into a result, so it never propagates.
    fn is_context_type(&self, t: TypeId) -> bool {
        let mut t = guff_types::alias::unalias_readonly(&self.prog.type_arena, t);
        let mut hops = 0;
        while let TypeData::Pointer(ptr) = self.prog.type_arena.get(t) {
            t = guff_types::alias::unalias_readonly(&self.prog.type_arena, ptr.elem());
            hops += 1;
            if hops > 8 {
                return false;
            }
        }
        let TypeData::Named(n) = self.prog.type_arena.get(t) else {
            return false;
        };
        let obj = n.obj();
        obj.name(&self.prog.object_arena) == "Context"
            && obj
                .pkg(&self.prog.object_arena)
                .is_some_and(|p| self.prog.package_arena.get(p).path() == "context")
    }

    // -- the walk ----------------------------------------------------------

    fn is_tainted(
        &mut self,
        v: Value,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH || !visited.insert((fid, v)) {
            return false;
        }
        match v {
            Value::Const(_) | Value::Builtin(_) | Value::Function(_) => false,
            Value::Param(pid) => {
                let idx = self
                    .func(fid)
                    .params
                    .iter()
                    .position(|(id, _)| id == pid);
                self.is_parameter_tainted(fid, idx, visited, depth + 1)
            }
            Value::FreeVar(fvid) => {
                // `isFreeVarTainted` searches the parent for the MakeClosure
                // that created this function and reads the matching binding;
                // guff records that binding on the FreeVar itself.
                let f = self.func(fid);
                let Some(parent) = f.parent else { return false };
                let outer = f.freevars.get(fvid).outer;
                self.is_tainted(outer, parent, visited, depth + 1)
            }
            Value::Global(gid) => {
                let g = self.prog.globals.get(gid);
                let tpkg = self.prog.packages.get(g.pkg).pkg;
                let path = self.prog.package_arena.get(tpkg).path();
                self.rule
                    .func_sources
                    .iter()
                    .any(|s| s.pkg == path && s.name == g.name)
            }
            Value::Instr(iid) => self.is_instr_tainted(iid, fid, visited, depth),
        }
    }

    fn is_instr_tainted(
        &mut self,
        iid: InstrId,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        // The instruction arena is borrowed from `self.prog`, which the
        // recursive calls also need; every operand is copied out first.
        enum Step {
            None,
            One(Value),
            Two(Value, Value),
            Many(Vec<Value>),
        }
        let step = {
            let func = self.func(fid);
            match func.instrs.get(iid) {
                InstrData::Call(_) => return self.is_call_tainted(iid, fid, visited, depth),
                InstrData::FieldAddr(_) => {
                    return self.is_field_access_tainted(iid, fid, visited, depth + 1)
                }
                InstrData::Alloc(_) => {
                    return self.is_alloc_tainted(iid, fid, visited, depth);
                }
                InstrData::MakeSlice(_) => {
                    return self.is_make_slice_tainted(iid, fid, visited, depth);
                }
                InstrData::IndexAddr(x) => Step::One(x.x),
                InstrData::UnOp(x) => Step::One(x.x),
                InstrData::BinOp(b) => Step::Two(b.x, b.y),
                InstrData::Phi(p) => Step::Many(p.edges.iter().flatten().copied().collect()),
                InstrData::Extract(e) => Step::One(e.tuple),
                InstrData::TypeAssert(t) => Step::One(t.x),
                InstrData::MakeInterface(m) => Step::One(m.x),
                InstrData::Slice(s) => Step::One(s.x),
                InstrData::Convert(c) => Step::One(c.x),
                InstrData::ChangeType(c) => Step::One(c.x),
                InstrData::Lookup(l) => Step::One(l.x),
                // Every other instruction — `MakeMap`, `MakeChan`, `Field`,
                // `ChangeInterface`, … — falls into upstream's `default`, which
                // does not propagate.
                _ => Step::None,
            }
        };
        match step {
            Step::None => false,
            Step::One(x) => self.is_tainted(x, fid, visited, depth + 1),
            Step::Two(x, y) => {
                self.is_tainted(x, fid, visited, depth + 1)
                    || self.is_tainted(y, fid, visited, depth + 1)
            }
            Step::Many(vs) => vs
                .into_iter()
                .any(|x| self.is_tainted(x, fid, visited, depth + 1)),
        }
    }

    /// `isTainted` of a call operand. A packed variadic tail is an
    /// `*ssa.Slice` of an `*ssa.Alloc` whose `IndexAddr` stores hold the
    /// elements: two steps deeper than an ordinary argument, sharing `visited`.
    fn is_operand_tainted(
        &mut self,
        arg: &Operand,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        match arg {
            Operand::Value(v) => self.is_tainted(*v, fid, visited, depth),
            Operand::Packed(vs) => vs
                .iter()
                .any(|&v| self.is_tainted(v, fid, visited, depth + 2)),
        }
    }

    fn is_call_tainted(
        &mut self,
        iid: InstrId,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        let (is_invoke, recv, args, callee, is_builtin) = {
            let func = self.func(fid);
            let InstrData::Call(call) = func.instrs.get(iid) else {
                return false;
            };
            let common = &call.call;
            if self.is_sanitizer_call(common) {
                return false;
            }
            if self.is_source_func_call(common) {
                return true;
            }
            (
                common.method.is_some(),
                common.value,
                self.operands(fid, common),
                callee_or_closure(func, common),
                matches!(common.value, Value::Builtin(_)),
            )
        };

        if is_invoke {
            // Interface method call: the receiver is `Call.Value`, and the rest
            // of the arguments are checked too.
            if self.is_tainted(recv, fid, visited, depth + 1) {
                return true;
            }
            for arg in &args {
                if self.operand_is_context(arg, fid) {
                    continue;
                }
                if self.is_operand_tainted(arg, fid, visited, depth + 1) {
                    return true;
                }
            }
            return false;
        }

        let Some(callee) = callee else {
            // `append(dst, tainted...)`, `copy`, … — a builtin has no callee to
            // look inside, and upstream propagates from every argument.
            if is_builtin {
                for arg in &args {
                    if self.is_operand_tainted(arg, fid, visited, depth + 1) {
                        return true;
                    }
                }
            }
            return false;
        };
        let has_recv = func_recv_type(self.prog, self.prog.functions.get(callee)).is_some();
        let has_body = !self.prog.functions.get(callee).blocks.is_empty();

        if has_recv {
            // Static method call: the receiver is args[0].
            if let Some(recv_arg) = args.first() {
                if self.is_operand_tainted(recv_arg, fid, visited, depth + 1) {
                    return true;
                }
            }
            if has_body {
                return self.tainted_args_flow_to_return(iid, fid, callee, visited, depth + 1);
            }
            for arg in args.iter().skip(1) {
                if self.operand_is_context(arg, fid) {
                    continue;
                }
                if self.is_operand_tainted(arg, fid, visited, depth + 1) {
                    return true;
                }
            }
            return false;
        }

        if has_body {
            // A function of this package: upstream looks inside rather than
            // assuming, which is what keeps a constructor that parks its
            // tainted argument in an unrelated field from tainting the result.
            return self.tainted_args_flow_to_return(iid, fid, callee, visited, depth + 1);
        }
        // No body — stdlib and anything else outside the analysed package.
        // Every string helper lands here, and a tainted argument taints the
        // result.
        for arg in &args {
            if self.operand_is_context(arg, fid) {
                continue;
            }
            if self.is_operand_tainted(arg, fid, visited, depth + 1) {
                return true;
            }
        }
        false
    }

    /// `isContextType(arg.Type())`; a packed tail is a slice, never a context.
    fn operand_is_context(&self, arg: &Operand, fid: FuncId) -> bool {
        let Operand::Value(v) = arg else { return false };
        self.is_context_type(value_type_of(self.prog, self.func(fid), *v))
    }

    /// `isParameterTainted`.
    fn is_parameter_tainted(
        &mut self,
        fid: FuncId,
        param_idx: Option<usize>,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH {
            return false;
        }
        if let Some(idx) = param_idx {
            if self.param_cache.contains(&(fid, idx)) {
                return true;
            }
        }
        // `node := a.callGraph.Nodes[fn]`, and the two ways it can be empty
        // mean different things below.
        let Some(cg) = self.cg else {
            self.needs_graph = true;
            return false;
        };
        let has_node = cg.has_node(fid);
        let callers = cg.callers(fid);
        let is_entry_point = !has_node || callers.is_empty();

        // The index came from a `position` over this same arena, so the lookup
        // cannot miss — but a panic in an analyzer silently drops every finding
        // its worker would have produced (`compat/health.py`), so it is not
        // worth asserting.
        let param_type = param_idx.and_then(|idx| {
            let f = self.func(fid);
            f.params.iter().nth(idx).map(|(_, p)| p.typ)
        });
        if param_type.is_some_and(|t| self.is_source_type(t))
            && (is_entry_point || self.may_have_external_callers(fid))
        {
            if let Some(idx) = param_idx {
                self.param_cache.insert((fid, idx));
            }
            return true;
        }

        if !has_node {
            return false;
        }
        let Some(idx) = param_idx else { return false };
        let mut sites: std::borrow::Cow<'_, [(FuncId, InstrId)]> = callers.into();
        if sites.len() > MAX_CALLER_EDGES {
            // gosec v2.30.0 sorts the incoming edges before capping — by the
            // caller's `Func.String()`, then by `Site.Pos()`, stably — so the
            // truncation does not depend on CHA's construction order. Only
            // then: ordinary functions keep the graph's own order.
            let prog = self.prog;
            sites.to_mut().sort_by_cached_key(|&(caller, iid)| {
                (func_string(prog, caller), prog.functions.get(caller).pos(iid).0)
            });
        }
        // `edgesChecked` counts only the edges whose call has the argument,
        // so a call that cannot supply it does not use up the budget.
        let mut edges_checked = 0;
        for &(caller, iid) in sites.iter() {
            if edges_checked >= MAX_CALLER_EDGES {
                break;
            }
            let arg = {
                let f = self.func(caller);
                let Some(common) = call_common(f.instrs.get(iid)) else {
                    continue;
                };
                self.operand(caller, common, idx)
            };
            let Some(arg) = arg else { continue };
            edges_checked += 1;
            if self.is_operand_tainted(&arg, caller, visited, depth + 1) {
                self.param_cache.insert((fid, idx));
                return true;
            }
        }
        false
    }

    /// `mayHaveExternalCallers`: an exported bare function can be registered by
    /// a framework through dispatch the call graph never sees. Methods are
    /// excluded because CHA resolves interface dispatch to them.
    fn may_have_external_callers(&self, fid: FuncId) -> bool {
        let f = self.func(fid);
        if f.signature.is_none() || func_recv_type(self.prog, f).is_some() {
            return false;
        }
        if f.parent.is_some() {
            return false;
        }
        f.name
            .chars()
            .next()
            .is_some_and(|c| c.is_uppercase())
    }

    /// `isFieldAccessTainted` — field-sensitive, and CASE 1 is why a handler's
    /// `r.RemoteAddr` is tainted without any call-graph question being asked.
    fn is_field_access_tainted(
        &mut self,
        iid: InstrId,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH {
            return false;
        }
        let (base, field) = {
            let f = self.func(fid);
            let InstrData::FieldAddr(fa) = f.instrs.get(iid) else {
                return false;
            };
            (fa.x, fa.field)
        };
        let base_type = value_type_of(self.prog, self.func(fid), base);

        // CASE 1: the struct is a parameter of a source type. Every field of an
        // externally-supplied source is tainted, with no entry-point test.
        if self.is_source_type(base_type) {
            if matches!(base, Value::Param(_)) {
                return true;
            }
            return self.is_tainted(base, fid, visited, depth);
        }

        match base {
            // CASE 2/3: the struct came out of a call — look inside for a store
            // to *this* field.
            Value::Instr(base_iid) => {
                let kind = {
                    let f = self.func(fid);
                    match f.instrs.get(base_iid) {
                        InstrData::Call(c) => Some(("call", callee_or_closure(f, &c.call))),
                        InstrData::Extract(e) => match e.tuple {
                            Value::Instr(tid) => match f.instrs.get(tid) {
                                InstrData::Call(c) => Some(("extract", callee_or_closure(f, &c.call))),
                                _ => Some(("extract", None)),
                            },
                            _ => Some(("extract", None)),
                        },
                        InstrData::Alloc(_) => Some(("alloc", None)),
                        InstrData::UnOp(_) => Some(("unop", None)),
                        InstrData::Phi(_) => Some(("phi", None)),
                        InstrData::FieldAddr(_) => Some(("fieldaddr", None)),
                        _ => None,
                    }
                };
                match kind {
                    Some(("call", callee)) => {
                        if let Some(callee) = callee {
                            if !self.prog.functions.get(callee).blocks.is_empty() {
                                return self.is_field_tainted_via_call(
                                    base_iid, fid, field, callee, visited, depth,
                                );
                            }
                        }
                        self.is_tainted(base, fid, visited, depth)
                    }
                    Some(("extract", callee)) => {
                        if let Some(callee) = callee {
                            if !self.prog.functions.get(callee).blocks.is_empty() {
                                let tuple_iid = {
                                    let f = self.func(fid);
                                    match f.instrs.get(base_iid) {
                                        InstrData::Extract(e) => match e.tuple {
                                            Value::Instr(t) => Some(t),
                                            _ => None,
                                        },
                                        _ => None,
                                    }
                                };
                                if let Some(t) = tuple_iid {
                                    return self.is_field_tainted_via_call(
                                        t, fid, field, callee, visited, depth,
                                    );
                                }
                            }
                        }
                        self.is_tainted(base, fid, visited, depth)
                    }
                    Some(("alloc", _)) => {
                        self.is_field_of_alloc_tainted(base_iid, fid, field, visited, depth)
                    }
                    Some(("unop", _)) => {
                        let inner = {
                            let f = self.func(fid);
                            match f.instrs.get(base_iid) {
                                InstrData::UnOp(u) => u.x,
                                _ => return false,
                            }
                        };
                        self.is_field_tainted_on_value(inner, fid, field, visited, depth)
                    }
                    Some(("phi", _)) => {
                        let edges: Vec<Value> = {
                            let f = self.func(fid);
                            match f.instrs.get(base_iid) {
                                InstrData::Phi(p) => p.edges.iter().flatten().copied().collect(),
                                _ => return false,
                            }
                        };
                        edges.into_iter().any(|e| {
                            self.is_field_tainted_on_value(e, fid, field, visited, depth + 1)
                        })
                    }
                    Some(("fieldaddr", _)) => {
                        self.is_field_access_tainted(base_iid, fid, visited, depth)
                    }
                    _ => self.is_tainted(base, fid, visited, depth),
                }
            }
            _ => self.is_tainted(base, fid, visited, depth),
        }
    }

    fn is_field_tainted_on_value(
        &mut self,
        v: Value,
        fid: FuncId,
        field: usize,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH {
            return false;
        }
        let Value::Instr(iid) = v else {
            return self.is_tainted(v, fid, visited, depth);
        };
        enum K {
            Call(Option<FuncId>),
            ExtractOf(Option<InstrId>, Option<FuncId>),
            Alloc,
            Phi(Vec<Value>),
            Other,
        }
        let k = {
            let f = self.func(fid);
            match f.instrs.get(iid) {
                InstrData::Call(c) => K::Call(callee_or_closure(f, &c.call)),
                InstrData::Extract(e) => match e.tuple {
                    Value::Instr(t) => match f.instrs.get(t) {
                        InstrData::Call(c) => K::ExtractOf(Some(t), callee_or_closure(f, &c.call)),
                        _ => K::Other,
                    },
                    _ => K::Other,
                },
                InstrData::Alloc(_) => K::Alloc,
                InstrData::Phi(p) => K::Phi(p.edges.iter().flatten().copied().collect()),
                _ => K::Other,
            }
        };
        match k {
            K::Call(Some(callee)) if !self.prog.functions.get(callee).blocks.is_empty() => {
                self.is_field_tainted_via_call(iid, fid, field, callee, visited, depth)
            }
            K::Call(_) => self.is_tainted(v, fid, visited, depth),
            K::ExtractOf(Some(t), Some(callee))
                if !self.prog.functions.get(callee).blocks.is_empty() =>
            {
                self.is_field_tainted_via_call(t, fid, field, callee, visited, depth)
            }
            K::ExtractOf(..) => self.is_tainted(v, fid, visited, depth),
            K::Alloc => self.is_field_of_alloc_tainted(iid, fid, field, visited, depth),
            K::Phi(edges) => {
                if !visited.insert((fid, v)) {
                    return false;
                }
                edges.into_iter().any(|e| {
                    self.is_field_tainted_on_value(e, fid, field, visited, depth + 1)
                })
            }
            K::Other => self.is_tainted(v, fid, visited, depth),
        }
    }

    /// `isFieldOfAllocTainted`: stores to `alloc.field`, in the same function.
    fn is_field_of_alloc_tainted(
        &mut self,
        alloc: InstrId,
        fid: FuncId,
        field: usize,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        for val in self.stores_to_field(alloc, fid, field) {
            if self.is_tainted(val, fid, visited, depth + 1) {
                return true;
            }
        }
        false
    }

    /// The values stored into `alloc`'s `field`, via its `FieldAddr` referrers.
    ///
    /// Only direct field stores, as upstream. Through x/tools v0.44 go/ssa
    /// wrote an addressable composite literal straight into its target
    /// (`t1 = &t0.cmd; *t1 = os.Getenv(…)`), and guff — which fills a
    /// `complit` temporary and copies the struct across — followed that copy
    /// back to recover the same answer. v0.50 (golangci-lint 2.14.0) builds the
    /// temporary too, so `h := holder{cmd: taint}` leaves `h` with no field
    /// store and upstream's walk finds nothing; so does this one now.
    fn stores_to_field(&self, alloc: InstrId, fid: FuncId, field: usize) -> Vec<Value> {
        let func = self.func(fid);
        let mut out = Vec::new();
        for &r in referrers(func, Value::Instr(alloc)) {
            let InstrData::FieldAddr(fa) = func.instrs.get(r) else {
                continue;
            };
            if fa.field != field {
                continue;
            }
            for &fr in referrers(func, Value::Instr(r)) {
                if let InstrData::Store(st) = func.instrs.get(fr) {
                    if st.addr == Value::Instr(r) {
                        out.push(st.val);
                    }
                }
            }
        }
        out
    }

    /// `isFieldTaintedViaCall`: look inside the callee for the allocation it
    /// returns and ask whether *this* field was assigned from a tainted
    /// argument.
    fn is_field_tainted_via_call(
        &mut self,
        call: InstrId,
        caller: FuncId,
        field: usize,
        callee: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH || !visited.insert((caller, Value::Instr(call))) {
            return false;
        }
        let returned: Vec<Value> = {
            let f = self.prog.functions.get(callee);
            let mut out = Vec::new();
            for (_, block) in f.live_blocks() {
                for &iid in &block.instrs {
                    if let InstrData::Return(r) = f.instrs.get(iid) {
                        out.extend(r.results.iter().copied());
                    }
                }
            }
            out
        };
        for ret in returned {
            let Some(alloc) = self.trace_to_alloc(ret, callee) else {
                continue;
            };
            if !visited.insert((callee, Value::Instr(alloc))) {
                continue;
            }
            for val in self.stores_to_field(alloc, callee, field) {
                if self.is_callee_value_tainted(val, callee, call, caller, visited, depth + 1) {
                    return true;
                }
            }
        }
        false
    }

    /// `traceToAlloc`.
    fn trace_to_alloc(&self, v: Value, fid: FuncId) -> Option<InstrId> {
        let mut seen: HashSet<Value> = HashSet::new();
        let mut cur = v;
        loop {
            if !seen.insert(cur) {
                return None;
            }
            let Value::Instr(iid) = cur else { return None };
            let f = self.prog.functions.get(fid);
            match f.instrs.get(iid) {
                InstrData::Alloc(_) => return Some(iid),
                InstrData::MakeInterface(m) => cur = m.x,
                InstrData::ChangeType(c) => cur = c.x,
                InstrData::Convert(c) => cur = c.x,
                InstrData::UnOp(u) => cur = u.x,
                InstrData::Phi(p) => {
                    let edges: Vec<Value> = p.edges.iter().flatten().copied().collect();
                    for e in edges {
                        if let Some(a) = self.trace_to_alloc_seen(e, fid, &mut seen) {
                            return Some(a);
                        }
                    }
                    return None;
                }
                _ => return None,
            }
        }
    }

    fn trace_to_alloc_seen(
        &self,
        v: Value,
        fid: FuncId,
        seen: &mut HashSet<Value>,
    ) -> Option<InstrId> {
        if !seen.insert(v) {
            return None;
        }
        let Value::Instr(iid) = v else { return None };
        let f = self.prog.functions.get(fid);
        match f.instrs.get(iid) {
            InstrData::Alloc(_) => Some(iid),
            InstrData::MakeInterface(m) => self.trace_to_alloc_seen(m.x, fid, seen),
            InstrData::ChangeType(c) => self.trace_to_alloc_seen(c.x, fid, seen),
            InstrData::Convert(c) => self.trace_to_alloc_seen(c.x, fid, seen),
            InstrData::UnOp(u) => self.trace_to_alloc_seen(u.x, fid, seen),
            InstrData::Phi(p) => {
                let edges: Vec<Value> = p.edges.iter().flatten().copied().collect();
                edges
                    .into_iter()
                    .find_map(|e| self.trace_to_alloc_seen(e, fid, seen))
            }
            _ => None,
        }
    }

    /// `isCalleValueTainted`: a value *inside* the callee, with parameters
    /// mapped back to the caller's arguments.
    fn is_callee_value_tainted(
        &mut self,
        v: Value,
        callee: FuncId,
        call: InstrId,
        caller: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH || !visited.insert((callee, v)) {
            return false;
        }
        if let Value::Param(pid) = v {
            let idx = self
                .prog
                .functions
                .get(callee)
                .params
                .iter()
                .position(|(id, _)| id == pid);
            let Some(idx) = idx else { return false };
            let arg = {
                let f = self.func(caller);
                call_common(f.instrs.get(call))
                    .and_then(|c| self.operand(caller, c, idx))
            };
            return arg.is_some_and(|a| self.is_operand_tainted(&a, caller, visited, depth));
        }
        if matches!(v, Value::Const(_)) {
            return false;
        }
        let Value::Instr(iid) = v else {
            return self.is_tainted(v, callee, visited, depth);
        };
        enum K {
            Call(Vec<Value>, bool, bool),
            One(Value),
            Two(Value, Value),
            Many(Vec<Value>),
            Fallback,
        }
        let k = {
            let f = self.prog.functions.get(callee);
            match f.instrs.get(iid) {
                // A packed tail ends the walk: upstream marks the `*ssa.Slice`
                // visited, finds no case for it, and falls back to
                // `isTainted`, which answers false for a visited value. So
                // `j.path = filepath.Join(dir, name)` in a constructor does not
                // carry `dir`'s taint, and `j.path = strings.TrimSpace(dir)` does.
                InstrData::Call(c) => K::Call(
                    self.operands(callee, &c.call)
                        .into_iter()
                        .filter_map(|a| match a {
                            Operand::Value(v) => Some(v),
                            Operand::Packed(_) => None,
                        })
                        .collect(),
                    self.is_sanitizer_call(&c.call),
                    self.is_source_func_call(&c.call),
                ),
                InstrData::Extract(e) => K::One(e.tuple),
                InstrData::Phi(p) => K::Many(p.edges.iter().flatten().copied().collect()),
                InstrData::BinOp(b) => K::Two(b.x, b.y),
                InstrData::Convert(c) => K::One(c.x),
                InstrData::ChangeType(c) => K::One(c.x),
                InstrData::FieldAddr(fa) => K::One(fa.x),
                InstrData::UnOp(u) => K::One(u.x),
                _ => K::Fallback,
            }
        };
        match k {
            K::Call(_, true, _) => false,
            K::Call(_, _, true) => true,
            K::Call(args, _, _) => args.into_iter().any(|a| {
                self.is_callee_value_tainted(a, callee, call, caller, visited, depth + 1)
            }),
            K::One(x) => self.is_callee_value_tainted(x, callee, call, caller, visited, depth + 1),
            K::Two(x, y) => {
                self.is_callee_value_tainted(x, callee, call, caller, visited, depth + 1)
                    || self.is_callee_value_tainted(y, callee, call, caller, visited, depth + 1)
            }
            K::Many(vs) => vs.into_iter().any(|x| {
                self.is_callee_value_tainted(x, callee, call, caller, visited, depth + 1)
            }),
            K::Fallback => self.is_tainted(v, callee, visited, depth),
        }
    }

    /// `doTaintedArgsFlowToReturn`: which arguments are tainted, and does any
    /// of the corresponding parameters reach a `return`?
    fn tainted_args_flow_to_return(
        &mut self,
        call: InstrId,
        caller: FuncId,
        callee: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        if depth > MAX_TAINT_DEPTH {
            return false;
        }
        let args: Vec<Operand> = {
            let f = self.func(caller);
            match call_common(f.instrs.get(call)) {
                Some(c) => self.operands(caller, c),
                None => return false,
            }
        };
        let mut tainted_idx: Vec<usize> = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            if self.operand_is_context(arg, caller) {
                continue;
            }
            if self.is_operand_tainted(arg, caller, visited, depth) {
                tainted_idx.push(i);
            }
        }
        if tainted_idx.is_empty() {
            return false;
        }
        let tainted_params: HashSet<Value> = {
            let f = self.prog.functions.get(callee);
            let ids: Vec<Value> = f.params.iter().map(|(id, _)| Value::Param(id)).collect();
            tainted_idx
                .iter()
                .filter_map(|&i| ids.get(i).copied())
                .collect()
        };
        let returned: Vec<Value> = {
            let f = self.prog.functions.get(callee);
            let mut out = Vec::new();
            for (_, block) in f.live_blocks() {
                for &iid in &block.instrs {
                    if let InstrData::Return(r) = f.instrs.get(iid) {
                        out.extend(r.results.iter().copied());
                    }
                }
            }
            out
        };
        for ret in returned {
            let mut seen: HashSet<Value> = HashSet::new();
            if self.value_reachable_from_params(ret, callee, &tainted_params, &mut seen, 0) {
                return true;
            }
        }
        false
    }

    /// `call.Call.Args` as go/ssa has them: a non-spread variadic tail is one
    /// operand, so operand *i* lines up with the callee's parameter *i*.
    fn operands(&self, fid: FuncId, common: &CallCommon) -> Vec<Operand> {
        let args = &common.args;
        let cut = self
            .variadic_tail_start(fid, common)
            .map_or(args.len(), |k| k.min(args.len()));
        let mut out: Vec<Operand> = args[..cut].iter().copied().map(Operand::Value).collect();
        if cut < args.len() {
            out.push(Operand::Packed(args[cut..].to_vec()));
        }
        out
    }

    /// `self.operands(fid, common)[i]`, without building the others.
    fn operand(&self, fid: FuncId, common: &CallCommon, i: usize) -> Option<Operand> {
        let args = &common.args;
        match self.variadic_tail_start(fid, common) {
            Some(cut) if i > cut => None,
            Some(cut) if i == cut => args
                .get(cut..)
                .filter(|tail| !tail.is_empty())
                .map(|tail| Operand::Packed(tail.to_vec())),
            _ => args.get(i).copied().map(Operand::Value),
        }
    }

    /// Where the arguments go/ssa would have packed into a variadic array
    /// begin, for a call that did not spread a slice (`f(a, b, c)` against
    /// `func(a T, rest ...T)`). `None` when nothing is packed: a spread call
    /// (`f(a, xs...)`), a non-variadic callee, or a callee whose signature is
    /// not available.
    ///
    /// guff records the spread in [`CallCommon::ellipsis`] and passes the tail
    /// through as ordinary arguments rather than building the array, so an
    /// analyzer that wants go/ssa's *view* of the operands has to subtract the
    /// tail back out ([`Self::operands`]).
    fn variadic_tail_start(&self, fid: FuncId, common: &CallCommon) -> Option<usize> {
        if common.ellipsis {
            return None;
        }
        // A synthetic wrapper hands on its own variadic parameter, which is the
        // slice already; its call records no spread.
        if matches!(
            self.func(fid).build_strategy,
            BuildStrategy::Wrapper | BuildStrategy::Bound | BuildStrategy::InstantiationWrapper
        ) {
            return None;
        }
        // `append` is the one variadic builtin. go/ssa gives it the signature
        // recorded at the call and packs its tail like any other; the
        // SSA builtin itself carries no signature.
        if let Value::Builtin(b) = common.value {
            return (self.prog.builtins.get(b).name == "append").then_some(1);
        }
        let sig = match common.method {
            Some(obj) => obj.typ(&self.prog.object_arena)?,
            None => value_type_of(self.prog, self.func(fid), common.value),
        }
        .underlying(&self.prog.type_arena);
        let TypeData::Signature(s) = self.prog.type_arena.get(sig) else {
            return None;
        };
        if !s.variadic() {
            return None;
        }
        let n_params = guff_types::tuple::tuple_len(&self.prog.type_arena, s.params());
        if n_params == 0 {
            return None;
        }
        // `set_call_func` pushes a concrete receiver ahead of the actuals when
        // it turns a method value into a static call; in interface invoke mode
        // the receiver rides in `common.value` and the arguments start at 0.
        let recv_offset = usize::from(common.method.is_none() && s.recv().is_some());
        Some(recv_offset + n_params - 1)
    }

    /// `valueReachableFromParams`: data-derivation inside one function body.
    fn value_reachable_from_params(
        &self,
        v: Value,
        fid: FuncId,
        tainted_params: &HashSet<Value>,
        seen: &mut HashSet<Value>,
        depth: u32,
    ) -> bool {
        if depth > 30 || !seen.insert(v) {
            return false;
        }
        match v {
            Value::Param(_) => tainted_params.contains(&v),
            Value::Const(_) | Value::Global(_) | Value::FreeVar(_) => false,
            Value::Builtin(_) | Value::Function(_) => false,
            Value::Instr(iid) => {
                let f = self.prog.functions.get(fid);
                let next: Vec<Value> = match f.instrs.get(iid) {
                    InstrData::Alloc(_) => {
                        let mut out = Vec::new();
                        for &r in referrers(f, v) {
                            match f.instrs.get(r) {
                                InstrData::Store(st) if st.addr == v => out.push(st.val),
                                InstrData::FieldAddr(_) => {
                                    for &fr in referrers(f, Value::Instr(r)) {
                                        if let InstrData::Store(st) = f.instrs.get(fr) {
                                            if st.addr == Value::Instr(r) {
                                                out.push(st.val);
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        out
                    }
                    InstrData::Call(c) => {
                        // Upstream reads `call.Call.Args`, and go/ssa has
                        // already replaced a non-spread variadic tail with one
                        // `Slice` of a fresh `Alloc [N]T` — whose elements this
                        // walk cannot reach, because its `Alloc` arm follows
                        // only direct and `FieldAddr` stores, never `IndexAddr`
                        // (`isTainted`'s own `Alloc` arm does follow it; this
                        // one does not). guff passes the tail through
                        // individually instead, so reading every argument here
                        // sees a flow upstream has lost.
                        let cut = self.variadic_tail_start(fid, &c.call);
                        let mut out: Vec<Value> = match cut {
                            Some(k) => c.call.args.iter().take(k).copied().collect(),
                            None => c.call.args.clone(),
                        };
                        out.push(c.call.value);
                        out
                    }
                    InstrData::Phi(p) => p.edges.iter().flatten().copied().collect(),
                    InstrData::UnOp(u) => vec![u.x],
                    InstrData::BinOp(b) => vec![b.x, b.y],
                    InstrData::Convert(c) => vec![c.x],
                    InstrData::ChangeType(c) => vec![c.x],
                    InstrData::MakeInterface(m) => vec![m.x],
                    InstrData::TypeAssert(t) => vec![t.x],
                    InstrData::Slice(s) => vec![s.x],
                    InstrData::FieldAddr(fa) => vec![fa.x],
                    InstrData::IndexAddr(i) => vec![i.x],
                    InstrData::Extract(e) => vec![e.tuple],
                    InstrData::Lookup(l) => vec![l.x],
                    _ => Vec::new(),
                };
                next.into_iter()
                    .any(|x| self.value_reachable_from_params(x, fid, tainted_params, seen, depth + 1))
            }
        }
    }

    /// The `*ssa.Alloc` case: a local whose stores decide its taint.
    fn is_alloc_tainted(
        &mut self,
        iid: InstrId,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        let vals: Vec<Value> = {
            let f = self.func(fid);
            let me = Value::Instr(iid);
            let mut out = Vec::new();
            for &r in referrers(f, me) {
                match f.instrs.get(r) {
                    InstrData::Store(st) => out.push(st.val),
                    // Arrays and slices: a variadic call's arguments are stored
                    // through `IndexAddr`, which is how upstream reaches the
                    // elements of the slice go/ssa packs them into.
                    InstrData::IndexAddr(_) => {
                        for &ir in referrers(f, Value::Instr(r)) {
                            if let InstrData::Store(st) = f.instrs.get(ir) {
                                out.push(st.val);
                            }
                        }
                    }
                    _ => {}
                }
            }
            out
        };
        vals.into_iter()
            .any(|v| self.is_tainted(v, fid, visited, depth + 1))
    }

    fn is_make_slice_tainted(
        &mut self,
        iid: InstrId,
        fid: FuncId,
        visited: &mut HashSet<Site>,
        depth: u32,
    ) -> bool {
        let vals: Vec<Operand> = {
            let f = self.func(fid);
            let me = Value::Instr(iid);
            let mut out = Vec::new();
            for &r in referrers(f, me) {
                match f.instrs.get(r) {
                    InstrData::Store(st) => out.push(Operand::Value(st.val)),
                    InstrData::Call(c) => {
                        // In the packed tail the slice is stored into the
                        // array, so the call is no referrer of it.
                        let ops = self.operands(fid, &c.call);
                        if ops.contains(&Operand::Value(me)) {
                            out.extend(ops.into_iter().filter(|a| *a != Operand::Value(me)));
                        }
                    }
                    _ => {}
                }
            }
            out
        };
        vals.into_iter()
            .any(|v| self.is_operand_tainted(&v, fid, visited, depth + 1))
    }
}
