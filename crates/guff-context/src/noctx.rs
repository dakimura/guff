//! Port of [`github.com/sonatard/noctx`](https://github.com/sonatard/noctx)
//! v0.5.1.
//!
//! Upstream resolves every `ngFuncMessages` key to a `*types.Func` through
//! `analysisutil.ObjectOf` / `TypeOf` + `MethodOf`, then walks `buildssa`'s
//! `SrcFuncs` and reports each `CallInstruction` whose `StaticCallee`'s object
//! is one of them (`analysisutil.Called`) at `instr.Pos()`. This port does the
//! same over the shared `buildir` program, which is what makes it agree on:
//!
//! - a function or method value held in a local (`f := http.Get; f(url)`,
//!   `m := cli.Get; m(url)`, `f = http.Head; f(url)`): lifting turns the call
//!   into a static one, through the `$bound` / `$thunk` wrapper whose object is
//!   the method. A value that reaches the call through a φ, a closure's free
//!   variable or a package-level variable is not static and is not reported;
//! - `defer` / `go`, which upstream reports at the keyword (`Defer.Pos()` /
//!   `Go.Pos()`), not at the call's `(`;
//! - code SSA never builds: statements after a `return`, a `panic`, a `for {}`
//!   or a no-return call such as `log.Fatal` (buildssa installs ctrlflow's
//!   `NoReturn`, as `buildir` does);
//! - the **direct-import gate**: `ObjectOf` / `TypeOf` look only in
//!   `pass.Pkg.Imports()`, so a package that calls `(*http.Client).Get` on a
//!   client it got from a dependency, without importing `net/http` itself, is
//!   not checked for that function at all;
//! - `ObjectOf`'s fallback to the package's own scope when `pass.Pkg.Name()`
//!   equals the key's package: a package named `net` that does not import
//!   `net` has its own `Listen`, `Dial`, … reported, with the full name
//!   `<its path>.Listen` and an empty message (`ngFuncMessages` has no such
//!   key, so `"%s %s"` leaves a trailing space).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff_analysis::code;
use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::emit::static_callee;
use guff_ssa::instr::InstrData;
use guff_types::arena::ObjectData;
use guff_types::signature::signature_recv;
fn ng_messages() -> &'static HashMap<&'static str, &'static str> {
    static M: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    M.get_or_init(|| {
        HashMap::from([
            ("net.Listen", "must not be called. use (*net.ListenConfig).Listen"),
            (
                "net.ListenPacket",
                "must not be called. use (*net.ListenConfig).ListenPacket",
            ),
            ("net.Dial", "must not be called. use (*net.Dialer).DialContext"),
            (
                "net.DialTimeout",
                "must not be called. use (*net.Dialer).DialContext with (*net.Dialer).Timeout",
            ),
            (
                "net.LookupCNAME",
                "must not be called. use (*net.Resolver).LookupCNAME with a context",
            ),
            (
                "net.LookupHost",
                "must not be called. use (*net.Resolver).LookupHost with a context",
            ),
            (
                "net.LookupIP",
                "must not be called. use (*net.Resolver).LookupIPAddr with a context",
            ),
            (
                "net.LookupPort",
                "must not be called. use (*net.Resolver).LookupPort with a context",
            ),
            (
                "net.LookupSRV",
                "must not be called. use (*net.Resolver).LookupSRV with a context",
            ),
            (
                "net.LookupMX",
                "must not be called. use (*net.Resolver).LookupMX with a context",
            ),
            (
                "net.LookupNS",
                "must not be called. use (*net.Resolver).LookupNS with a context",
            ),
            (
                "net.LookupTXT",
                "must not be called. use (*net.Resolver).LookupTXT with a context",
            ),
            (
                "net.LookupAddr",
                "must not be called. use (*net.Resolver).LookupAddr with a context",
            ),
            (
                "net/http.Get",
                "must not be called. use net/http.NewRequestWithContext and (*net/http.Client).Do(*http.Request)",
            ),
            (
                "net/http.Head",
                "must not be called. use net/http.NewRequestWithContext and (*net/http.Client).Do(*http.Request)",
            ),
            (
                "net/http.Post",
                "must not be called. use net/http.NewRequestWithContext and (*net/http.Client).Do(*http.Request)",
            ),
            (
                "net/http.PostForm",
                "must not be called. use net/http.NewRequestWithContext and (*net/http.Client).Do(*http.Request)",
            ),
            (
                "(*net/http.Client).Get",
                "must not be called. use (*net/http.Client).Do(*http.Request)",
            ),
            (
                "(*net/http.Client).Head",
                "must not be called. use (*net/http.Client).Do(*http.Request)",
            ),
            (
                "(*net/http.Client).Post",
                "must not be called. use (*net/http.Client).Do(*http.Request)",
            ),
            (
                "(*net/http.Client).PostForm",
                "must not be called. use (*net/http.Client).Do(*http.Request)",
            ),
            (
                "net/http.NewRequest",
                "must not be called. use net/http.NewRequestWithContext",
            ),
            (
                "net/http/httptest.NewRequest",
                "must not be called. use net/http/httptest.NewRequestWithContext",
            ),
            (
                "(*database/sql.DB).Begin",
                "must not be called. use (*database/sql.DB).BeginTx",
            ),
            (
                "(*database/sql.DB).Exec",
                "must not be called. use (*database/sql.DB).ExecContext",
            ),
            (
                "(*database/sql.DB).Ping",
                "must not be called. use (*database/sql.DB).PingContext",
            ),
            (
                "(*database/sql.DB).Prepare",
                "must not be called. use (*database/sql.DB).PrepareContext",
            ),
            (
                "(*database/sql.DB).Query",
                "must not be called. use (*database/sql.DB).QueryContext",
            ),
            (
                "(*database/sql.DB).QueryRow",
                "must not be called. use (*database/sql.DB).QueryRowContext",
            ),
            (
                "(*database/sql.Tx).Exec",
                "must not be called. use (*database/sql.Tx).ExecContext",
            ),
            (
                "(*database/sql.Tx).Prepare",
                "must not be called. use (*database/sql.Tx).PrepareContext",
            ),
            (
                "(*database/sql.Tx).Query",
                "must not be called. use (*database/sql.Tx).QueryContext",
            ),
            (
                "(*database/sql.Tx).QueryRow",
                "must not be called. use (*database/sql.Tx).QueryRowContext",
            ),
            (
                "(*database/sql.Tx).Stmt",
                "must not be called. use (*database/sql.Tx).StmtContext",
            ),
            (
                "(*database/sql.Stmt).Exec",
                "must not be called. use (*database/sql.Conn).ExecContext",
            ),
            (
                "(*database/sql.Stmt).Query",
                "must not be called. use (*database/sql.Conn).QueryContext",
            ),
            (
                "(*database/sql.Stmt).QueryRow",
                "must not be called. use (*database/sql.Conn).QueryRowContext",
            ),
            (
                "os/exec.Command",
                "must not be called. use os/exec.CommandContext",
            ),
            (
                "crypto/tls.Dial",
                "must not be called. use (*crypto/tls.Dialer).DialContext",
            ),
            (
                "crypto/tls.DialWithDialer",
                "must not be called. use (*crypto/tls.Dialer).DialContext with NetDialer",
            ),
            (
                "(*crypto/tls.Conn).Handshake",
                "must not be called. use (*crypto/tls.Conn).HandshakeContext",
            ),
        ])
    })
}

/// `analysisutil.RemoveVendor`: everything after the first `vendor/`.
fn remove_vendor(path: &str) -> &str {
    match path.find("vendor/") {
        Some(i) => &path[i + "vendor/".len()..],
        None => path,
    }
}

/// The package part of an `ngFuncMessages` key: `net` for `net.Dial`,
/// `net/http` for `(*net/http.Client).Get` (upstream splits on `.` and trims
/// the parentheses and `*`).
fn key_package(key: &str) -> &str {
    let k = key.trim_start_matches('(').trim_start_matches('*');
    match k.find('.') {
        Some(i) => &k[..i],
        None => k,
    }
}

/// `pass.Pkg.Imports()` as paths, vendor-stripped as `LookupFromImports`
/// compares them.
fn direct_imports(pass: &Pass<'_>) -> HashSet<String> {
    let mut out = HashSet::new();
    for file in pass.files() {
        for spec in &file.imports {
            if let Ok(path) = guff_types::resolver::validated_import_path(&spec.path.value) {
                out.insert(remove_vendor(&path).to_string());
            }
        }
    }
    out
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let msgs = ng_messages();
    let imports = direct_imports(pass);
    // `typeFuncs`: the keys whose package is a direct import resolve; the rest
    // are dropped. With none left upstream returns before reading the SSA.
    let any_resolved = msgs.keys().any(|k| imports.contains(key_package(k)));
    // ObjectOf's own-scope fallback (only `net.*` keys can meet it: every
    // other key's package path has a `/`, never equal to a package name).
    let own_net = !imports.contains("net") && remove_vendor(pass.pkg().name.as_str()) == "net";
    if !any_resolved && !own_net {
        return Ok(None);
    }

    let mut pending: Vec<(u32, String)> = Vec::new();
    {
        let ir = pass
            .result_of::<BuildIrResult>(buildir::analyzer())
            .ok_or_else(|| "noctx requires the buildir analyzer".to_string())?;
        let prog = &ir.prog;
        let types = &prog.type_arena;
        let objects = &prog.object_arena;
        let packages = &prog.package_arena;
        let mut names: HashMap<guff_types::arena::ObjectId, Option<String>> = HashMap::new();
        for &fid in ir.src_funcs_with_methods() {
            let f = prog.functions.get(fid);
            for (_, blk) in f.live_blocks() {
                for &iid in &blk.instrs {
                    let common = match f.instrs.get(iid) {
                        InstrData::Call(c) => &c.call,
                        InstrData::Defer(d) => &d.call,
                        InstrData::Go(g) => &g.call,
                        _ => continue,
                    };
                    let Some(callee) = static_callee(prog, f, common) else {
                        continue;
                    };
                    let Some(obj) = prog.functions.get(callee).object else {
                        continue;
                    };
                    let message = names
                        .entry(obj)
                        .or_insert_with(|| {
                            if !matches!(objects.get(obj), ObjectData::Func(_)) {
                                return None;
                            }
                            let name = code::type_func_name(types, objects, packages, obj);
                            if let Some(msg) = msgs.get(name.as_str()) {
                                return imports
                                    .contains(key_package(&name))
                                    .then(|| format!("{name} {msg}"));
                            }
                            // ObjectOf's fallback: `pass.Pkg.Scope().Lookup(name)`
                            // — a package-level func of this package.
                            if own_net
                                && obj.pkg(objects) == Some(ir.type_pkg)
                                && obj
                                    .typ(objects)
                                    .is_some_and(|sig| signature_recv(types, sig).is_none())
                                && msgs.contains_key(format!("net.{}", obj.name(objects)).as_str())
                            {
                                return Some(format!("{name} "));
                            }
                            None
                        })
                        .clone();
                    if let Some(message) = message {
                        let pos = f.pos(iid);
                        if pos.is_valid() {
                            pending.push((pos.0 as u32, message));
                        }
                    }
                }
            }
        }
    }
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "noctx",
        doc: "finds function calls without context.Context",
        url: "https://github.com/sonatard/noctx",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    })
}
