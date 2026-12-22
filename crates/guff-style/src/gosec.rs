//! Port of [`github.com/securego/gosec`](https://github.com/securego/gosec)
//! (golangci-lint wrapper in `pkg/golinters/gosec`).
//!
//! Implemented rules (AST / types-info only):
//! - **G101** — potential hardcoded credentials (name pattern + zxcvbn entropy /
//!   known secret regexes on AssignStmt / ValueSpec / BinaryExpr / CompositeLit)
//! - **G102** — bind to all interfaces (`net.Listen` / `crypto/tls.Listen` address)
//! - **G103** — `unsafe` calls (`Pointer` / `String` / `StringData` / `Slice` / `SliceData`)
//! - **G104** — unchecked errors
//! - **G106** — `ssh.InsecureIgnoreHostKey`
//! - **G107** — HTTP request with variable URL (SSRF; Ident-only like upstream
//!   `ResolveVar`; BasicLit/Const safe; full TryResolve DEFERRED)
//! - **G108** — blank import of `net/http/pprof`
//! - **G109** — `strconv.Atoi` result converted to `int16`/`int32`
//! - **G110** — potential decompression bomb (`io.Copy`/`CopyBuffer` from archive reader)
//! - **G111** — `http.Dir("/")` directory traversal
//! - **G112** — `http.Server` without `ReadHeaderTimeout`/`ReadTimeout` (Slowloris)
//! - **G114** — `net/http` serve helpers without timeouts
//! - **G115** — integer overflow conversion (SSA + range analysis; see
//!   `gosec_g115`)
//! - **G118** — context propagation failure: an uncalled `cancel`, a goroutine on
//!   `context.Background`/`TODO`, or a non-terminating loop with no `ctx.Done()`
//!   guard (SSA; see `gosec_g118`)
//! - **G122** — `filepath.Walk`/`WalkDir` callback path into race-prone `os` sinks (AST approx of SSA)
//! - **G123** — `tls.Config` sets `VerifyPeerCertificate` but leaves session
//!   resumption able to skip it (SSA; see `gosec_g123`)
//! - **G124** — `http.Cookie` missing Secure / HttpOnly / SameSite (AST approx of SSA rule)
//! - **G125** — `url.JoinPath` / `(*url.URL).JoinPath` element not known to be escaped
//! - **G201** — SQL string formatting
//! - **G202** — SQL string concatenation
//! - **G203** — `html/template` non-escaping helpers with non-literal args
//! - **G204** — subprocess launched with non-literal args (`os/exec` / `syscall` / `execabs`;
//!   full `resolve.go` `TryResolve`, incl. the parameter/field exemption in the
//!   executable-name slot — see `FileDecls` for why resolution is file-local)
//! - **G301** — poor directory permissions (`os.Mkdir` / `MkdirAll`; default ≤ `0o750`)
//! - **G302** — poor file permissions (`os.OpenFile` / `Chmod`; default ≤ `0o600`)
//! - **G303** — tempfile creation under predictable shared `/tmp` paths
//! - **G306** — poor `WriteFile` permissions (default ≤ `0o600`)
//! - **G401** — weak hash (`crypto/md5` / `crypto/sha1` `New`/`Sum`)
//! - **G402** — bad `tls.Config` settings (InsecureSkipVerify, PreferServerCipherSuites,
//!   MinVersion / MaxVersion, CipherSuites)
//! - **G403** — weak RSA key (`crypto/rsa.GenerateKey` bits < 2048)
//! - **G404** — weak RNG (`math/rand` / `math/rand/v2`)
//! - **G405** — weak encryption (`crypto/des` / `crypto/rc4`)
//! - **G406** — deprecated weak hash (`golang.org/x/crypto/{md4,ripemd160}`)
//! - **G501–G507** — blocklisted imports
//! - **G601** — implicit memory aliasing in a `range` loop, below Go 1.22 (see
//!   `gosec_g601`)
//! - **G602** — slice index / bounds out of range (SSA; see `gosec_g602`)
//! - **G702 / G703 / G704 / G705 / G706 / G710** — command injection, path traversal, SSRF,
//!   XSS, log injection and open redirect: one taint engine over five tables of
//!   sources, sinks and sanitizers (SSA; see `gosec_taint`)
//!
//! Message format matches golangci: `"Gxxx: <what>"`.
//!
//! DEFERRED: remaining rules (G113, G116–G117, G119–G121, G307
//! config-gated, and the taint rules the
//! engine has no table for — G701 SQL, G704 SSRF, G707–G709),
//! full `gosec:disable` block directives / per-rule
//! `config` map, G107 local
//! string-lit TryResolve, G102 Ident const resolution, concurrency.
//!
//! Every rule above is gated against golangci-lint 2.12.2 at check level by
//! `compat/golden/cases/gosec` — including the **severity** golangci attaches
//! to gosec findings and to no other linter's.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff::ast::{
    AssignStmt, BinaryExpr, CallExpr, CompositeLit, Decl, Expr, File, Ident, ImportSpec, SelectorExpr,
    Spec,
    ValueSpec,
};
use guff::token::Token;
use guff::commentmap::{node_end, node_pos};
use guff::walk::{preorder, NodeRef};
use guff_analysis::code;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn};
use guff_types::arena::{ObjectData, ObjectId, TypeData};
use guff_types::typestring::type_string;
use regex::Regex;

use crate::options::{FilePermOptions, G104Options, GosecOptions};

struct RuleDef {
    id: &'static str,
    /// For call rules: `(pkg_path, func_name)`.
    calls: &'static [(&'static str, &'static str)],
    /// For import rules: `(import_path, description)`.
    imports: &'static [(&'static str, &'static str)],
    /// When true, import rule only matches blank imports (`import _ "…"`).
    blank_import_only: bool,
    /// Call-rule message body (after `"Gxxx: "`).
    call_what: &'static str,
}

const RULES: &[RuleDef] = &[
    RuleDef {
        id: "G103",
        calls: &[
            ("unsafe", "Pointer"),
            ("unsafe", "String"),
            ("unsafe", "StringData"),
            ("unsafe", "Slice"),
            ("unsafe", "SliceData"),
        ],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of unsafe calls should be audited",
    },
    RuleDef {
        id: "G106",
        calls: &[("golang.org/x/crypto/ssh", "InsecureIgnoreHostKey")],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of ssh InsecureIgnoreHostKey should be audited",
    },
    RuleDef {
        id: "G108",
        calls: &[],
        imports: &[(
            "net/http/pprof",
            "Profiling endpoint is automatically exposed on /debug/pprof",
        )],
        blank_import_only: true,
        call_what: "",
    },
    RuleDef {
        id: "G114",
        calls: &[
            ("net/http", "ListenAndServe"),
            ("net/http", "ListenAndServeTLS"),
            ("net/http", "Serve"),
            ("net/http", "ServeTLS"),
        ],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of net/http serve function that has no support for setting timeouts",
    },
    RuleDef {
        id: "G401",
        calls: &[
            ("crypto/md5", "New"),
            ("crypto/md5", "Sum"),
            ("crypto/sha1", "New"),
            ("crypto/sha1", "Sum"),
        ],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of weak cryptographic primitive",
    },
    RuleDef {
        id: "G404",
        // gosec v2.30.0 `rules/rand.go`, verbatim (v2.29.0 added `ExpFloat64`,
        // `Perm`, `Shuffle` and v2's `Uint`; v2.30.0 took `Shuffle` out again
        // in both packages).
        calls: &[
            ("math/rand", "New"),
            ("math/rand", "Read"),
            ("math/rand", "ExpFloat64"),
            ("math/rand", "Float32"),
            ("math/rand", "Float64"),
            ("math/rand", "Int"),
            ("math/rand", "Int31"),
            ("math/rand", "Int31n"),
            ("math/rand", "Int63"),
            ("math/rand", "Int63n"),
            ("math/rand", "Intn"),
            ("math/rand", "NormFloat64"),
            ("math/rand", "Perm"),
            ("math/rand", "Uint32"),
            ("math/rand", "Uint64"),
            ("math/rand/v2", "New"),
            ("math/rand/v2", "ExpFloat64"),
            ("math/rand/v2", "Float32"),
            ("math/rand/v2", "Float64"),
            ("math/rand/v2", "Int"),
            ("math/rand/v2", "Int32"),
            ("math/rand/v2", "Int32N"),
            ("math/rand/v2", "Int64"),
            ("math/rand/v2", "Int64N"),
            ("math/rand/v2", "IntN"),
            ("math/rand/v2", "N"),
            ("math/rand/v2", "NormFloat64"),
            ("math/rand/v2", "Perm"),
            ("math/rand/v2", "Uint"),
            ("math/rand/v2", "Uint32"),
            ("math/rand/v2", "Uint32N"),
            ("math/rand/v2", "Uint64"),
            ("math/rand/v2", "Uint64N"),
            ("math/rand/v2", "UintN"),
        ],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of weak random number generator (math/rand or math/rand/v2 instead of crypto/rand)",
    },
    RuleDef {
        id: "G405",
        calls: &[
            ("crypto/des", "NewCipher"),
            ("crypto/des", "NewTripleDESCipher"),
            ("crypto/rc4", "NewCipher"),
        ],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of weak cryptographic primitive",
    },
    RuleDef {
        id: "G406",
        calls: &[
            ("golang.org/x/crypto/md4", "New"),
            ("golang.org/x/crypto/ripemd160", "New"),
        ],
        imports: &[],
        blank_import_only: false,
        call_what: "Use of deprecated weak cryptographic primitive",
    },
    RuleDef {
        id: "G501",
        calls: &[],
        imports: &[(
            "crypto/md5",
            "Blocklisted import crypto/md5: weak cryptographic primitive",
        )],
        blank_import_only: false,
        call_what: "",
    },
    RuleDef {
        id: "G502",
        calls: &[],
        imports: &[(
            "crypto/des",
            "Blocklisted import crypto/des: weak cryptographic primitive",
        )],
        blank_import_only: false,
        call_what: "",
    },
    RuleDef {
        id: "G503",
        calls: &[],
        imports: &[(
            "crypto/rc4",
            "Blocklisted import crypto/rc4: weak cryptographic primitive",
        )],
        blank_import_only: false,
        call_what: "",
    },
    RuleDef {
        id: "G504",
        calls: &[],
        imports: &[(
            "net/http/cgi",
            "Blocklisted import net/http/cgi: Go versions < 1.6.3 are vulnerable to Httpoxy attack: (CVE-2016-5386)",
        )],
        blank_import_only: false,
        call_what: "",
    },
    RuleDef {
        id: "G505",
        calls: &[],
        imports: &[(
            "crypto/sha1",
            "Blocklisted import crypto/sha1: weak cryptographic primitive",
        )],
        blank_import_only: false,
        call_what: "",
    },
    RuleDef {
        id: "G506",
        calls: &[],
        imports: &[(
            "golang.org/x/crypto/md4",
            "Blocklisted import golang.org/x/crypto/md4: deprecated and weak cryptographic primitive",
        )],
        blank_import_only: false,
        call_what: "",
    },
    RuleDef {
        id: "G507",
        calls: &[],
        imports: &[(
            "golang.org/x/crypto/ripemd160",
            "Blocklisted import golang.org/x/crypto/ripemd160: deprecated and weak cryptographic primitive",
        )],
        blank_import_only: false,
        call_what: "",
    },
];

/// Synthetic rule ids handled outside [`RULES`] (arg-sensitive / AST-pattern).
const EXTRA_RULE_IDS: &[&str] = &[
    "G101", "G102", "G104", "G107", "G109", "G110", "G111", "G112", "G115", "G117", "G118", "G120",
    "G122", "G124", "G125",
    "G119", "G123", "G201", "G202",
    "G203",
    "G204", "G301", "G302", "G303", "G304", "G305", "G306", "G402", "G403", "G601", "G602",
    // gosec v2.29.0: runs by default in golangci-lint 2.14.0.
    "G407",
    // The taint engine's rules (`gosec_taint`), all SSA analyzers.
    "G702", "G703", "G704", "G705", "G706", "G710",
];

// The `rules/fileperms.go` defaults, now only the starting point:
// `linters.settings.gosec.config.G30x` overrides each one, and the message text
// is built from whatever is in force. See [`FilePermOptions`].
const G403_MIN_BITS: i64 = 2048;

const G301_CALLS: &[(&str, &str)] = &[("os", "Mkdir"), ("os", "MkdirAll")];
const G302_CALLS: &[(&str, &str)] = &[("os", "OpenFile"), ("os", "Chmod")];
const G306_CALLS: &[(&str, &str)] = &[("os", "WriteFile"), ("io/ioutil", "WriteFile")];
const G303_CALLS: &[(&str, &str)] = &[
    ("os", "Create"),
    ("os", "WriteFile"),
    ("io/ioutil", "WriteFile"),
];
const G403_CALLS: &[(&str, &str)] = &[("crypto/rsa", "GenerateKey")];
/// `NewDirectoryTraversal`'s default pattern.
pub(crate) const G111_PATTERN: &str = r#"http\.Dir\("\/"\)|http\.Dir\('\/'\)"#;
const G107_CALLS: &[(&str, &str)] = &[
    ("net/http", "Do"),
    ("net/http", "Get"),
    ("net/http", "Head"),
    ("net/http", "Post"),
    ("net/http", "PostForm"),
    ("net/http", "RoundTrip"),
];
const G203_CALLS: &[(&str, &str)] = &[
    ("html/template", "CSS"),
    ("html/template", "HTML"),
    ("html/template", "HTMLAttr"),
    ("html/template", "JS"),
    ("html/template", "JSStr"),
    ("html/template", "Srcset"),
    ("html/template", "URL"),
];
const G109_ATOI: (&str, &str) = ("strconv", "Atoi");
const G110_READER_CALLS: &[(&str, &str)] = &[
    ("compress/gzip", "NewReader"),
    ("compress/zlib", "NewReader"),
    ("compress/zlib", "NewReaderDict"),
    ("compress/bzip2", "NewReader"),
    ("compress/flate", "NewReader"),
    ("compress/flate", "NewReaderDict"),
    ("compress/lzw", "NewReader"),
    ("archive/tar", "NewReader"),
    ("archive/zip", "NewReader"),
];
const G110_COPY_CALLS: &[(&str, &str)] = &[("io", "Copy"), ("io", "CopyBuffer")];
/// Upstream: `^(/(usr|var))?/tmp(/.*)?$`
const G303_TMP_PATTERN: &str = r"^(/(usr|var))?/tmp(/.*)?$";
const G303_WHAT: &str = "File creation in shared tmp directory without using ioutil.Tempfile";
const G107_WHAT: &str = "Potential HTTP request made with variable url";
const G122_WHAT: &str = "Filesystem operation in filepath.Walk/WalkDir callback uses race-prone path; consider root-scoped APIs (e.g. os.Root) to prevent symlink TOCTOU traversal";
const G109_WHAT: &str =
    "Potential Integer overflow made by strconv.Atoi result conversion to int16/32";
const G110_WHAT: &str = "Potential DoS vulnerability via decompression bomb";
const G112_WHAT: &str =
    "Potential Slowloris Attack because ReadHeaderTimeout is not configured in the http.Server";
const G203_WHAT: &str = "The used method does not auto-escape HTML. This can potentially lead to 'Cross-site Scripting' vulnerabilities, in case the attacker controls the input.";

const G101_WHAT: &str = "Potential hardcoded credentials";
/// Upstream default: `(?i)passwd|pass|password|pwd|secret|token|pw|apiKey|bearer|cred`
const G101_NAME_PATTERN: &str = r"(?i)passwd|pass|password|pwd|secret|token|pw|apiKey|bearer|cred";

struct SecretPattern {
    name: &'static str,
    re: &'static str,
}

/// Subset of securego/gosec `secretsPatterns` (enough for common tokens / keys).
const G101_SECRET_PATTERNS: &[SecretPattern] = &[
    SecretPattern {
        name: "RSA private key",
        re: r"-----BEGIN RSA PRIVATE KEY-----",
    },
    SecretPattern {
        name: "SSH (DSA) private key",
        re: r"-----BEGIN DSA PRIVATE KEY-----",
    },
    SecretPattern {
        name: "SSH (EC) private key",
        re: r"-----BEGIN EC PRIVATE KEY-----",
    },
    SecretPattern {
        name: "PGP private key block",
        re: r"-----BEGIN PGP PRIVATE KEY BLOCK-----",
    },
    SecretPattern {
        name: "Slack Token",
        re: r"xox[pborsa]-[0-9]{12}-[0-9]{12}-[0-9]{12}-[a-z0-9]{32}",
    },
    SecretPattern {
        name: "AWS API Key",
        re: r"AKIA[0-9A-Z]{16}",
    },
    SecretPattern {
        name: "AWS Temporary Access Key",
        re: r"ASIA[0-9A-Z]{16}",
    },
    SecretPattern {
        name: "Amazon MWS Auth Token",
        re: r"amzn\.mws\.[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
    },
    SecretPattern {
        name: "AWS AppSync GraphQL Key",
        re: r"da2-[a-z0-9]{26}",
    },
    SecretPattern {
        name: "GitHub personal access token",
        re: r"ghp_[a-zA-Z0-9]{36}",
    },
    SecretPattern {
        name: "GitHub fine-grained access token",
        re: r"github_pat_[a-zA-Z0-9]{22}_[a-zA-Z0-9]{59}",
    },
    SecretPattern {
        name: "GitHub action temporary token",
        re: r"ghs_[a-zA-Z0-9]{36}",
    },
    SecretPattern {
        name: "Google API Key",
        re: r"AIza[0-9A-Za-z\-_]{35}",
    },
    SecretPattern {
        name: "Google Cloud Platform OAuth",
        re: r"[0-9]+-[0-9A-Za-z_]{32}\.apps\.googleusercontent\.com",
    },
    SecretPattern {
        name: "Google (GCP) Service-account",
        re: r#""type": "service_account""#,
    },
    SecretPattern {
        name: "Google OAuth Access Token",
        re: r"ya29\.[0-9A-Za-z\-_]+",
    },
    SecretPattern {
        name: "Generic API Key",
        re: r#"[aA][pP][iI]_?[kK][eE][yY].*[''|"][0-9a-zA-Z]{32,45}[''|"]"#,
    },
    SecretPattern {
        name: "Generic Secret",
        re: r#"[sS][eE][cC][rR][eE][tT].*[''|"][0-9a-zA-Z]{32,45}[''|"]"#,
    },
    SecretPattern {
        name: "Heroku API Key",
        re: r"[hH][eE][rR][oO][kK][uU].*[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}",
    },
    SecretPattern {
        name: "MailChimp API Key",
        re: r"[0-9a-f]{32}-us[0-9]{1,2}",
    },
    SecretPattern {
        name: "Mailgun API Key",
        re: r"key-[0-9a-zA-Z]{32}",
    },
    SecretPattern {
        name: "Password in URL",
        re: r#"[a-zA-Z]{3,10}://[a-zA-Z0-9.\-_+]{1,64}:[a-zA-Z0-9.\-_!$%&*+=^()]{1,128}@[a-zA-Z0-9.\-_]+(:[0-9]+)?(/[^"'\s]*)?(["'\s]|$)"#,
    },
    SecretPattern {
        name: "Slack Webhook",
        re: r"https://hooks\.slack\.com/services/T[a-zA-Z0-9_]{8}/B[a-zA-Z0-9_]{8}/[a-zA-Z0-9_]{24}",
    },
    SecretPattern {
        name: "Stripe API Key",
        re: r"sk_live_[0-9a-zA-Z]{24}",
    },
    SecretPattern {
        name: "Stripe Restricted API Key",
        re: r"rk_live_[0-9a-zA-Z]{24}",
    },
    SecretPattern {
        name: "Square Access Token",
        re: r"sq0atp-[0-9A-Za-z\-_]{22}",
    },
    SecretPattern {
        name: "Square OAuth Secret",
        re: r"sq0csp-[0-9A-Za-z\-_]{43}",
    },
    SecretPattern {
        name: "Telegram Bot API Key",
        re: r"[0-9]+:AA[0-9A-Za-z\-_]{33}",
    },
    SecretPattern {
        name: "Twilio API Key",
        re: r"SK[0-9a-fA-F]{32}",
    },
    SecretPattern {
        name: "Twitter Access Token",
        re: r"[tT][wW][iI][tT][tT][eE][rR].*[1-9][0-9]+-[0-9a-zA-Z]{40}",
    },
    SecretPattern {
        name: "Twitter OAuth",
        re: r#"[tT][wW][iI][tT][tT][eE][rR].*[''|"][0-9a-zA-Z]{35,44}[''|"]"#,
    },
];

const G204_CALLS: &[(&str, &str)] = &[
    ("os/exec", "Command"),
    ("os/exec", "CommandContext"),
    ("syscall", "Exec"),
    ("syscall", "ForkExec"),
    ("syscall", "StartProcess"),
    ("golang.org/x/sys/execabs", "Command"),
    ("golang.org/x/sys/execabs", "CommandContext"),
];

const G102_CALLS: &[(&str, &str)] = &[("net", "Listen"), ("crypto/tls", "Listen")];

/// gosec `issue.Score` (`Low = iota`, `Medium`, `High`) — ordered, so
/// golangci's `i.Severity >= severity` comparison is a plain `>=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Score {
    Low,
    Medium,
    High,
}

impl Score {
    /// golangci-lint `convertScoreToString`, which is what lands in the
    /// `Severity` field of a gosec issue. gosec is the only linter golangci
    /// grades this way — every other one leaves the field empty — so this is
    /// the only place guff sets `Diagnostic::severity`.
    fn as_str(self) -> &'static str {
        match self {
            Score::Low => "low",
            Score::Medium => "medium",
            Score::High => "high",
        }
    }
}

/// golangci-lint `convertToScore`: `""`/`"low"` → Low, and anything
/// unrecognized disables the filter (upstream returns `-1`, which every score
/// compares `>=` against).
fn threshold_score(s: &str) -> Option<Score> {
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "low" => Some(Score::Low),
        "medium" => Some(Score::Medium),
        "high" => Some(Score::High),
        _ => None,
    }
}

/// `(severity, confidence)` per rule id, from gosec v2.26.1 rule metadata.
///
/// Only rules guff implements are listed; unknown ids fall back to `Low/Low`
/// so a new rule is never silently filtered out before it has a row here.
const RULE_SCORES: &[(&str, Score, Score)] = &[
    ("G101", Score::High, Score::Low),
    ("G102", Score::Medium, Score::High),
    ("G103", Score::Low, Score::High),
    ("G104", Score::Low, Score::High),
    ("G106", Score::Medium, Score::High),
    ("G107", Score::Medium, Score::Medium),
    ("G108", Score::High, Score::High),
    ("G109", Score::High, Score::Medium),
    ("G110", Score::Medium, Score::Medium),
    ("G111", Score::Medium, Score::Medium),
    ("G112", Score::Medium, Score::Low),
    ("G114", Score::Medium, Score::High),
    ("G115", Score::High, Score::Medium),
    ("G117", Score::Medium, Score::Medium),
    // G118 grades each of its three checks separately; see `issue_scores`.
    ("G118", Score::Medium, Score::High),
    ("G120", Score::Medium, Score::High),
    // G119 grades its two messages separately; see `issue_scores`.
    ("G119", Score::High, Score::High),
    ("G123", Score::High, Score::High),
    ("G122", Score::High, Score::Medium),
    ("G124", Score::Medium, Score::High),
    ("G125", Score::Medium, Score::Medium),
    ("G201", Score::Medium, Score::High),
    ("G202", Score::Medium, Score::High),
    ("G203", Score::Medium, Score::Low),
    ("G204", Score::Medium, Score::High),
    ("G301", Score::Medium, Score::High),
    ("G302", Score::Medium, Score::High),
    ("G303", Score::Medium, Score::High),
    ("G304", Score::Medium, Score::High),
    ("G305", Score::Medium, Score::High),
    ("G306", Score::Medium, Score::High),
    ("G401", Score::Medium, Score::High),
    // G402 is message-dependent; see `issue_scores`.
    ("G402", Score::High, Score::High),
    ("G403", Score::Medium, Score::High),
    ("G404", Score::High, Score::Medium),
    ("G405", Score::Medium, Score::High),
    ("G406", Score::Medium, Score::High),
    ("G407", Score::High, Score::High),
    ("G501", Score::Medium, Score::High),
    ("G502", Score::Medium, Score::High),
    ("G503", Score::Medium, Score::High),
    ("G504", Score::Medium, Score::High),
    ("G505", Score::Medium, Score::High),
    ("G506", Score::Medium, Score::High),
    ("G507", Score::Medium, Score::High),
    ("G601", Score::Medium, Score::Medium),
    ("G602", Score::Low, Score::High),
    // taint/analyzer.go grades every taint finding `rule.Severity` /
    // `issue.High`; the severities are the four `taint.RuleInfo`s in
    // `analyzers/analyzerslist.go`. "CRITICAL" maps to High — gosec has no
    // fourth score.
    ("G702", Score::High, Score::High),
    ("G703", Score::High, Score::High),
    ("G704", Score::High, Score::High),
    ("G705", Score::Medium, Score::High),
    ("G706", Score::Low, Score::High),
    ("G710", Score::Medium, Score::High),
];

/// Severity/confidence for one finding.
///
/// Upstream attaches these per `NewIssue` call, not per rule, so the few rules
/// that grade their own findings need the message to disambiguate. G402:
/// `InsecureSkipVerify set to true`, the version and cipher findings are
/// High/High; `InsecureSkipVerify may be set to true` is High/Low;
/// `PreferServerCipherSuites set to false` is Medium/High and its `may be`
/// variant Medium/Low.
fn issue_scores(rule: &str, msg: &str) -> (Score, Score) {
    if rule == "G402" {
        let may = msg.contains(" may be set to ");
        if msg.contains("PreferServerCipherSuites") {
            return (Score::Medium, if may { Score::Low } else { Score::High });
        }
        if may {
            return (Score::High, Score::Low);
        }
    }
    if rule == "G119" && msg == crate::gosec_g119::MSG_SENSITIVE_REDIRECT_HEADER {
        // The store arm is High/High (the table's entry); re-adding a sensitive
        // header by name is High/Medium.
        return (Score::High, Score::Medium);
    }
    if rule == "G118" {
        // One analyzer id, three checks, three grades — the table's entry is
        // the lost-cancel one, so only the other two need naming here.
        if msg == crate::gosec_g118::MSG_BACKGROUND {
            return (Score::High, Score::Medium);
        }
        if msg == crate::gosec_g118::MSG_LOOP_WITHOUT_DONE {
            return (Score::High, Score::Low);
        }
    }
    RULE_SCORES
        .iter()
        .find(|(id, _, _)| *id == rule)
        .map(|(_, sev, conf)| (*sev, *conf))
        .unwrap_or((Score::Low, Score::Low))
}

fn enabled_rules(opts: &GosecOptions) -> HashSet<&'static str> {
    let mut ids: HashSet<&'static str> = RULES.iter().map(|r| r.id).collect();
    for id in EXTRA_RULE_IDS {
        ids.insert(id);
    }
    if !opts.includes.is_empty() {
        let want: HashSet<&str> = opts.includes.iter().map(String::as_str).collect();
        ids.retain(|id| want.contains(id));
    }
    if !opts.excludes.is_empty() {
        let skip: HashSet<&str> = opts.excludes.iter().map(String::as_str).collect();
        ids.retain(|id| !skip.contains(id));
    }
    ids
}

fn unquote_import(lit: &str) -> &str {
    lit.trim().trim_matches('"').trim_matches('`')
}

pub(crate) fn unquote_string_lit(value: &str) -> Option<String> {
    let v = value.trim();
    if (v.starts_with('"') && v.ends_with('"')) || (v.starts_with('`') && v.ends_with('`')) {
        Some(v[1..v.len() - 1].to_string())
    } else {
        None
    }
}

fn split_fq_name(fq: &str) -> Option<(&str, &str)> {
    let idx = fq.rfind('.')?;
    if idx == 0 || idx + 1 >= fq.len() {
        return None;
    }
    Some((&fq[..idx], &fq[idx + 1..]))
}

fn cut_vendor(path: &str) -> &str {
    if let Some(i) = path.rfind("vendor/") {
        &path[i + "vendor/".len()..]
    } else {
        path
    }
}

fn imported_pkg_path(pass: &Pass<'_>, pkg_ident: &Ident) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let &obj = info.uses.get(&pkg_ident.id)?;
    match artifacts.objects.get(obj) {
        ObjectData::PkgName(pn) => {
            let path = artifacts.packages.get(pn.imported()).path();
            Some(cut_vendor(path).to_string())
        }
        _ => None,
    }
}

/// AST approx of gosec G122 (SSA walk-symlink-race): race-prone `os`/`ioutil`
/// sinks fed by the callback path of `filepath.Walk` / `WalkDir` / `io/fs.WalkDir`.
///
/// Covers inline `FuncLit` callbacks (the common case). Named-function callbacks
/// and full SSA path-dependence remain DEFERRED.
/// The callback of a `Walk` / `WalkDir` call, resolved to something with a
/// body.
///
/// Upstream's `ResolveFuncs` answers an `*ssa.Value`, and its cases are exactly
/// these two plus the ones that cannot reach a function here: an
/// `*ssa.MakeClosure` (a literal, and also a **method value** — whose thunk
/// takes the receiver as parameter 0, so the string test rejects it), a `Phi`,
/// a `ChangeType` and a `*` load. A callback that arrives as a call result, a
/// struct field or the caller's own parameter resolves to nothing at all;
/// measured, upstream is silent on all three.
enum G122Callback<'a> {
    Lit(&'a guff::ast::FuncLit),
    Decl(&'a guff::ast::FuncDecl),
}

impl<'a> G122Callback<'a> {
    /// The name of the first parameter, which is the path the walk hands in.
    fn path_param(&self) -> Option<&str> {
        let params = match self {
            G122Callback::Lit(fl) => fl.ty.params.as_ref()?,
            G122Callback::Decl(fd) => fd.ty.params.as_ref()?,
        };
        let name = params
            .list
            .first()
            .and_then(|f| f.names.first())
            .map(|id| id.name.as_str())?;
        (!name.is_empty() && name != "_").then_some(name)
    }

    fn body_pos(&self) -> Option<guff::Pos> {
        match self {
            G122Callback::Lit(fl) => Some(fl.body.pos()),
            G122Callback::Decl(fd) => fd.body.as_ref().map(|b| b.pos()),
        }
    }

    fn node(&self) -> NodeRef<'a> {
        match self {
            G122Callback::Lit(fl) => NodeRef::FuncLit(fl),
            G122Callback::Decl(fd) => NodeRef::FuncDecl(fd),
        }
    }
}

fn check_g122_walk_call<'a>(
    pass: &Pass<'_>,
    call: &'a CallExpr,
    pkg: &str,
    name: &str,
    funcs: &HashMap<guff_types::ObjectId, &'a guff::ast::FuncDecl>,
    aliases: &HashMap<guff_types::ObjectId, guff_types::ObjectId>,
    seen: &mut HashSet<u32>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    let cb_idx = match (pkg, name) {
        ("path/filepath", "Walk" | "WalkDir") => 1usize,
        ("io/fs", "WalkDir") => 2usize,
        _ => return,
    };
    let Some(cb_expr) = call.args.get(cb_idx) else {
        return;
    };
    let cb = match cb_expr {
        Expr::FuncLit(fl) => G122Callback::Lit(fl),
        // A plain identifier: either a package-level function or a local that
        // was assigned one. In SSA both are the same `*ssa.Function` value.
        Expr::Ident(id) => {
            let Some(obj) = code::object_of(pass, id) else {
                return;
            };
            let target = aliases.get(&obj).copied().unwrap_or(obj);
            let Some(fd) = funcs.get(&target) else {
                return;
            };
            G122Callback::Decl(fd)
        }
        _ => return,
    };
    let Some(path_param) = cb.path_param() else {
        return;
    };
    let Some(body_pos) = cb.body_pos() else {
        return;
    };
    // Upstream's `pathDependsOn` is a backward walk from the sink argument
    // through BinOp / Convert / UnOp / **call arguments**, so anything derived
    // from the callback's path is still the callback's path — `cleanPath :=
    // filepath.Clean(path)` most of all, which is what coredns
    // `plugin/auto/walk.go` writes before `os.Open(cleanPath)`. Matching the
    // parameter's name alone saw none of it.
    //
    // Forward propagation over the body in source order stands in for the
    // backward SSA walk: an assignment whose right side mentions a tainted name
    // taints what it defines.
    let mut tainted: HashSet<String> = HashSet::new();
    tainted.insert(path_param.to_string());
    let root = body_pos;
    preorder(cb.node(), |n| {
        match n {
            // Upstream scans the callback's *own* blocks
            // (`scanCallbackForRaceSinks` walks `fn.Blocks`). A nested function
            // literal is a separate `ssa.Function` there, and the callback's
            // path parameter reaches it as a free variable, not as
            // `cb.Params[0]` — so `pathDependsOn` never matches and the sink is
            // not reported. authelia's `templates/util_test.go` puts its
            // `os.ReadFile(path)` inside a `t.Run(…, func(t *testing.T){ … })`
            // for exactly this shape.
            NodeRef::FuncLit(inner) if inner.body.pos() != root => return false,
            NodeRef::AssignStmt(assign) => {
                if assign
                    .rhs
                    .iter()
                    .any(|e| {
                        tainted
                            .iter()
                            .any(|t| expr_mentions_ident_nonvariadic(pass, e, t))
                    })
                {
                    for lhs in &assign.lhs {
                        if let Expr::Ident(id) = lhs {
                            if id.name != "_" {
                                tainted.insert(id.name.clone());
                            }
                        }
                    }
                }
            }
            NodeRef::ValueSpec(spec) => {
                if spec
                    .values
                    .iter()
                    .any(|e| {
                        tainted
                            .iter()
                            .any(|t| expr_mentions_ident_nonvariadic(pass, e, t))
                    })
                {
                    for id in &spec.names {
                        if id.name != "_" {
                            tainted.insert(id.name.clone());
                        }
                    }
                }
            }
            NodeRef::CallExpr(inner) => {
                for name in &tainted {
                    if let Some(pos) = g122_sink_pos(pass, inner, name) {
                        // `issuesByPos`: one named callback reached from three
                        // `Walk` calls is one finding, not three.
                        if seen.insert(pos) {
                            pending.push((pos, pos, format!("G122: {G122_WHAT}")));
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
        true
    });
}

const G201_WHAT: &str = "SQL string formatting";
const G202_WHAT: &str = "SQL string concatenation";

/// `sqlFormatRegexp` — a verb that is not one of `b d o x X f F p`.
///
/// The point of the exclusion list is that those verbs cannot carry a quote or
/// a keyword: `%d` is a number, `%p` a pointer. `%s` and `%v` can be anything.
fn sql_format_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"%[^bdoxXfFp]").unwrap())
}

/// gosec's `sqlCallIdents`: the receiver's *type string* and method name, with
/// the index of the argument that carries the query.
///
/// `GetCallInfo` answers with the receiver's type for a method call, which is
/// why this is keyed the way it is rather than by the declaring package.
const SQL_CALL_IDENTS: &[(&str, &str, usize)] = &[
    ("*database/sql.Conn", "ExecContext", 1),
    ("*database/sql.Conn", "QueryContext", 1),
    ("*database/sql.Conn", "QueryRowContext", 1),
    ("*database/sql.Conn", "PrepareContext", 1),
    ("*database/sql.DB", "Exec", 0),
    ("*database/sql.DB", "ExecContext", 1),
    ("*database/sql.DB", "Query", 0),
    ("*database/sql.DB", "QueryContext", 1),
    ("*database/sql.DB", "QueryRow", 0),
    ("*database/sql.DB", "QueryRowContext", 1),
    ("*database/sql.DB", "Prepare", 0),
    ("*database/sql.DB", "PrepareContext", 1),
    ("*database/sql.Tx", "Exec", 0),
    ("*database/sql.Tx", "ExecContext", 1),
    ("*database/sql.Tx", "Query", 0),
    ("*database/sql.Tx", "QueryContext", 1),
    ("*database/sql.Tx", "QueryRow", 0),
    ("*database/sql.Tx", "QueryRowContext", 1),
    ("*database/sql.Tx", "Prepare", 0),
    ("*database/sql.Tx", "PrepareContext", 1),
];

fn sql_keyword_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(SELECT|DELETE|INSERT|UPDATE|INTO|FROM|WHERE)( |\n|\r|\t)").unwrap())
}

/// The receiver type string `GetCallInfo` would answer for a method call.
///
/// It is a small, specific set of receiver shapes, and the ones it leaves out
/// are the point: `s.GetConnection(t).QueryContext(…)` has a call for a
/// receiver whose own callee is a *selector*, which `getCallInfo` has no case
/// for, so it returns an error and the rule never runs. dapr writes four of
/// those, and asking the type checker for the receiver's type instead — which
/// answers perfectly well — reports all four.
fn g202_recv_type(pass: &Pass<'_>, file: &File, recv: &Expr) -> Option<String> {
    match recv {
        // `expr.Obj != nil && expr.Obj.Kind == ast.Var`: a variable the parser
        // resolved *in this file*. Anything else yields the identifier's name,
        // which never matches a `*database/sql.…` key.
        Expr::Ident(id) => {
            let obj = code::object_of(pass, id)?;
            let artifacts = pass.pkg().type_artifacts.as_ref()?;
            if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
                return None;
            }
            let pos = obj.pos(&artifacts.objects);
            if pos < file.file_start.0 as u32 || pos > file.file_end.0 as u32 {
                return None;
            }
            type_name_of(pass, recv)
        }
        // `ctx.Info.TypeOf(expr.Sel)` — the selected field or method.
        Expr::SelectorExpr(sel) => g202_object_type_name(pass, &sel.sel),
        Expr::CallExpr(inner) => match &*inner.fun {
            Expr::Ident(id) if id.name == "new" && !inner.args.is_empty() => {
                type_name_of(pass, &inner.args[0])
            }
            // `f().Method()` resolves through `f`'s declaration to its first
            // result; a *method* call there does not resolve at all.
            Expr::Ident(id) => g202_func_first_result_type(pass, file, id),
            _ => None,
        },
        _ => None,
    }
}

fn g202_object_type_name(pass: &Pass<'_>, id: &Ident) -> Option<String> {
    let obj = code::object_of(pass, id)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = obj.typ(&artifacts.objects)?;
    Some(type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    ))
}

fn g202_func_first_result_type(pass: &Pass<'_>, file: &File, id: &Ident) -> Option<String> {
    let obj = code::object_of(pass, id)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let decl_pos = obj.pos(&artifacts.objects);
    if decl_pos < file.file_start.0 as u32 || decl_pos > file.file_end.0 as u32 {
        return None;
    }
    for decl in &file.decls {
        let Decl::FuncDecl(fd) = decl else {
            continue;
        };
        if fd.name.pos().0 as u32 != decl_pos {
            continue;
        }
        let results = fd.ty.results.as_ref()?;
        let first = results.list.first()?;
        let ty = first.ty.as_ref()?;
        return type_name_of(pass, ty);
    }
    None
}

/// `findQueryArg`: the argument taking raw SQL, for a call this rule knows.
fn g202_query_arg<'a>(pass: &Pass<'_>, file: &File, call: &'a CallExpr) -> Option<&'a Expr> {
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return None;
    };
    let recv = g202_recv_type(pass, file, &sel.x)?;
    let idx = SQL_CALL_IDENTS
        .iter()
        .find(|(t, m, _)| *t == recv && *m == sel.sel.name)
        .map(|(_, _, i)| *i)?;
    call.args.get(idx)
}

/// `GetBinaryExprOperands`: the leaves of a chain of binary expressions, in
/// source order. The operator is not consulted — upstream flattens any nesting.
fn binary_expr_operands<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    if let Expr::BinaryExpr(b) = e {
        binary_expr_operands(&b.x, out);
        binary_expr_operands(&b.y, out);
    } else {
        out.push(e);
    }
}

/// gosec's `TryResolve`: can every value in this subtree be pinned to a
/// constant?
///
/// `resolveIdent` is the load-bearing half and it is *syntactic*: an identifier
/// whose `ast.Object` is absent or is not a `Var` resolves to true, which covers
/// constants and — because Go's parser resolves objects per file — package-level
/// variables declared in another file. A `Var` is followed to its declaration,
/// and a parameter lands on an `*ast.Field`, which `TryResolve` has no case for
/// and therefore does not resolve. That is what makes `"… "+tableName` a
/// finding when `tableName` is a parameter.
fn g202_try_resolve(pass: &Pass<'_>, file: &File, e: &Expr) -> bool {
    // gosec v2.30.0: a constant expression is resolved (`os.DevNull`,
    // `string(typedConst)`, `(c)`), at every level of the recursion.
    if const_value(pass, e).is_some() {
        return true;
    }
    match e {
        Expr::BasicLit(_) => true,
        Expr::BinaryExpr(b) => {
            g202_try_resolve(pass, file, &b.x) && g202_try_resolve(pass, file, &b.y)
        }
        Expr::KeyValueExpr(kv) => {
            g202_try_resolve(pass, file, &kv.key) && g202_try_resolve(pass, file, &kv.value)
        }
        Expr::IndexExpr(i) => g202_try_resolve(pass, file, &i.x),
        Expr::SliceExpr(sl) => g202_try_resolve(pass, file, &sl.x),
        Expr::CompositeLit(lit) => {
            !lit.elts.is_empty() && lit.elts.iter().all(|el| g202_try_resolve(pass, file, el))
        }
        Expr::CallExpr(call) => {
            builder_string_is_const(pass, file, call, &mut |a| g202_try_resolve(pass, file, a))
        }
        Expr::Ident(id) => g202_resolve_ident(pass, file, id),
        _ => false,
    }
}

fn g202_resolve_ident(pass: &Pass<'_>, file: &File, id: &guff::ast::Ident) -> bool {
    let Some(obj) = code::object_of(pass, id) else {
        return true;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return true;
    }
    // `ast.Object` is filled by the parser, per file: a variable declared in
    // another file of the package has none, and resolves.
    let decl_pos = obj.pos(&artifacts.objects);
    let file_start = file.file_start.0 as u32;
    let file_end = file.file_end.0 as u32;
    if decl_pos < file_start || decl_pos > file_end {
        return true;
    }
    match g202_find_decl(file, decl_pos) {
        Some(G202Decl::Assign(rhs)) => {
            !rhs.is_empty() && rhs.iter().all(|e| g202_try_resolve(pass, file, e))
        }
        Some(G202Decl::Values(values)) => {
            !values.is_empty() && values.iter().all(|e| g202_try_resolve(pass, file, e))
        }
        // A parameter, a receiver, a named result, a `range` clause: upstream
        // reaches an `*ast.Field` or an `*ast.RangeStmt`, neither of which
        // `TryResolve` answers for.
        Some(G202Decl::Unresolvable) | None => false,
    }
}

enum G202Decl<'a> {
    Assign(&'a [Expr]),
    Values(&'a [Expr]),
    Unresolvable,
}

/// The declaration `ast.Object.Decl` would point at, found by position.
fn g202_find_decl(file: &File, decl_pos: u32) -> Option<G202Decl<'_>> {
    let mut found = None;
    preorder(NodeRef::File(file), |n| {
        if found.is_some() {
            return false;
        }
        match n {
            NodeRef::AssignStmt(a) if a.tok == Some(Token::DEFINE) => {
                if a.lhs.iter().any(|l| ident_pos_is(l, decl_pos)) {
                    found = Some(G202Decl::Assign(a.rhs.as_slice()));
                }
            }
            NodeRef::ValueSpec(spec) => {
                if spec.names.iter().any(|n| n.pos().0 as u32 == decl_pos) {
                    found = Some(G202Decl::Values(spec.values.as_slice()));
                }
            }
            NodeRef::Field(f) => {
                if f.names.iter().any(|n| n.pos().0 as u32 == decl_pos) {
                    found = Some(G202Decl::Unresolvable);
                }
            }
            NodeRef::RangeStmt(r) => {
                for e in [r.key.as_ref(), r.value.as_ref()].into_iter().flatten() {
                    if ident_pos_is(e, decl_pos) {
                        found = Some(G202Decl::Unresolvable);
                    }
                }
            }
            _ => {}
        }
        true
    });
    found
}

fn ident_pos_is(e: &Expr, pos: u32) -> bool {
    matches!(e, Expr::Ident(id) if id.pos().0 as u32 == pos)
}

/// gosec's `ConcatString`: the constant string an expression builds, if it
/// builds one at all.
///
/// `TryResolve` gates it, then the traversal accepts a string literal, an
/// identifier whose declaration is one, and `+` over those. Anything else — a
/// call, a `%`-formatted value — gives up.
fn g201_concat_string(pass: &Pass<'_>, file: &File, e: &Expr) -> Option<String> {
    if !g202_try_resolve(pass, file, e) {
        return None;
    }
    fn traverse(pass: &Pass<'_>, file: &File, e: &Expr, out: &mut String) -> bool {
        match e {
            Expr::BasicLit(_) => match string_lit_from_expr(e) {
                Some(s) => {
                    out.push_str(&s);
                    true
                }
                None => false,
            },
            Expr::BinaryExpr(b) if b.op == Token::ADD => {
                traverse(pass, file, &b.x, out) && traverse(pass, file, &b.y, out)
            }
            Expr::Ident(id) => {
                // `GetIdentStringValuesRecursive`: the string values the
                // identifier's declaration assigns.
                let Some(obj) = code::object_of(pass, id) else {
                    return false;
                };
                let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
                    return false;
                };
                let decl_pos = obj.pos(&artifacts.objects);
                let values: &[Expr] = match g202_find_decl(file, decl_pos) {
                    Some(G202Decl::Assign(rhs)) => rhs,
                    Some(G202Decl::Values(v)) => v,
                    _ => return false,
                };
                let mut any = false;
                for v in values {
                    if let Some(s) = string_lit_from_expr(v) {
                        out.push_str(&s);
                        any = true;
                    }
                }
                any
            }
            _ => false,
        }
    }
    let mut out = String::new();
    traverse(pass, file, e, &mut out).then_some(out)
}

/// `fmtCalls.AddAll("fmt", "Sprint", "Sprintf", "Sprintln", "Fprintf")`.
fn g201_fmt_call<'a>(pass: &Pass<'_>, e: &'a Expr) -> Option<(&'a CallExpr, &'static str)> {
    let Expr::CallExpr(call) = e else {
        return None;
    };
    let name = code::call_name(pass, &call.fun)?;
    let short = match name.as_str() {
        "fmt.Sprint" => "Sprint",
        "fmt.Sprintf" => "Sprintf",
        "fmt.Sprintln" => "Sprintln",
        "fmt.Fprintf" => "Fprintf",
        _ => return None,
    };
    Some((call, short))
}

/// `noIssueQuoted.Add("github.com/lib/pq", "QuoteIdentifier")`.
fn g201_is_quoted(pass: &Pass<'_>, e: &Expr) -> bool {
    code::call_name(pass, match e {
        Expr::CallExpr(c) => &c.fun,
        _ => return false,
    })
    .is_some_and(|n| n == "github.com/lib/pq.QuoteIdentifier")
}

/// `sqlStrFormat.checkFormatting`.
fn g201_check_formatting(
    pass: &Pass<'_>,
    file: &File,
    e: &Expr,
    pending: &mut Vec<(u32, u32, String)>,
) -> bool {
    let Some((call, which)) = g201_fmt_call(pass, e) else {
        return false;
    };
    let mut arg_index = 0usize;
    if which == "Fprintf" {
        // `os.Stdout` / `os.Stderr` as the writer is not a query.
        if let Some(Expr::SelectorExpr(sel)) = call.args.first() {
            if let Expr::Ident(id) = &*sel.x {
                if id.name == "os" && (sel.sel.name == "Stdout" || sel.sel.name == "Stderr") {
                    return false;
                }
            }
        }
        arg_index = 1;
    }
    if call.args.is_empty() {
        return false;
    }
    let Some(arg) = call.args.get(arg_index) else {
        return false;
    };
    let Some(formatter) = g201_concat_string(pass, file, arg) else {
        return false;
    };
    if formatter.is_empty() {
        return false;
    }
    // "If all formatter args are quoted or constant, then the SQL construction
    // is safe" — the check only runs when there *are* arguments after the
    // format string.
    if arg_index + 1 < call.args.len() {
        let all_safe = call.args[arg_index + 1..]
            .iter()
            .all(|a| g201_is_quoted(pass, a) || g202_try_resolve(pass, file, a));
        if all_safe {
            return false;
        }
    }
    if sql_keyword_re().is_match(&formatter) && sql_format_re().is_match(&formatter) {
        pending.push((
            e.pos().0 as u32,
            e.end().0 as u32,
            format!("G201: {G201_WHAT}"),
        ));
        return true;
    }
    false
}

/// G201 — SQL string formatting.
///
/// Upstream's `checkQuery` is indirect: the query argument has to be a plain
/// identifier, and the rule then finds that identifier's `:=` declaration in
/// the same file and asks whether *its* right-hand side is a risky
/// `fmt.Sprintf`. A query built inline (`db.QueryRow(fmt.Sprintf(…))`) is not a
/// finding, and neither is one whose variable came from a `var` block.
///
/// Returns whether `call` *was* one of `sqlCallIdents`' methods — upstream's
/// caller returns on that, not on having found an issue.
fn check_g201_call(
    pass: &Pass<'_>,
    file: &File,
    call: &CallExpr,
    pending: &mut Vec<(u32, u32, String)>,
) -> bool {
    let Some(query) = g202_query_arg(pass, file, call) else {
        return false;
    };
    let Expr::Ident(id) = query else {
        return true;
    };
    let Some(obj) = code::object_of(pass, id) else {
        return true;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return true;
    }
    let decl_pos = obj.pos(&artifacts.objects);
    let Some(G202Decl::Assign(rhs)) = g202_find_decl(file, decl_pos) else {
        return true;
    };
    for expr in rhs {
        if g201_check_formatting(pass, file, expr, pending) {
            break; // upstream stops at the first
        }
    }
    true
}

/// `GetStringRecursive`: a chain of string literals joined by `+`, with every
/// other leaf contributing the empty string.
///
/// That last part is the load-bearing half: `"SELECT a FROM t WHERE " + where`
/// reduces to `"SELECT a FROM t WHERE "`, which is what makes the SQL pattern
/// match on a query whose tainted part is unknowable.
fn g202_string_recursive(expr: &Expr) -> String {
    match expr {
        Expr::ParenExpr(inner) => g202_string_recursive(&inner.x),
        Expr::BinaryExpr(b) => {
            let mut out = g202_string_recursive(&b.x);
            out.push_str(&g202_string_recursive(&b.y));
            out
        }
        other => string_lit_from_expr(other).unwrap_or_default(),
    }
}

/// The file whose byte range holds `pos`.
fn g202_file_at<'a>(files: &'a [File], pos: u32) -> Option<&'a File> {
    files
        .iter()
        .find(|f| pos >= f.file_start.0 as u32 && pos <= f.file_end.0 as u32)
}

/// G202's identifier branch: the query is built up in a variable before the
/// call (`q := "SELECT …" + tainted`, or `q := "SELECT …"` then `q += tainted`).
///
/// This was deferred, and the whole of beats' browserhistory extension is in
/// it: three queries assembled as `` `SELECT …WHERE 1=1` + where + `ORDER BY…` ``
/// and handed to `QueryContext`. The direct branch could not see them because
/// the call's argument is an `*ast.Ident`.
///
/// Upstream's order matters and is not the obvious one:
///
///  1. a risky concatenation *in the declaration* reports straight away, with
///     no SQL-pattern test — the call is already a SQL sink;
///  2. only then does `hasSQLPattern` gate the search for a later mutation;
///  3. that search accepts `q += tainted` and `q = q + tainted`, and nothing
///     else.
fn check_g202_ident_query(
    pass: &Pass<'_>,
    files: &[File],
    file: &File,
    call: &CallExpr,
    pending: &mut Vec<(u32, u32, String)>,
) {
    let Some(query) = g202_query_arg(pass, file, call) else {
        return;
    };
    let Expr::Ident(id) = query else {
        return;
    };
    let Some(obj) = code::object_of(pass, id) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return;
    }
    let decl_pos = obj.pos(&artifacts.objects);
    // `filesToSearch` is the package for a package-level variable and the
    // call's own file otherwise; the declaration is looked for in whichever
    // file holds it.
    let Some(decl_file) = g202_file_at(files, decl_pos) else {
        return;
    };
    let rhs: &[Expr] = match g202_find_decl(decl_file, decl_pos) {
        Some(G202Decl::Assign(rhs)) => rhs,
        Some(G202Decl::Values(values)) => values,
        Some(G202Decl::Unresolvable) | None => return,
    };

    // 1. `findInjectionInBranch`, before any pattern test.
    for expr in rhs {
        if !matches!(expr, Expr::BinaryExpr(_)) {
            continue;
        }
        let mut operands = Vec::new();
        binary_expr_operands(expr, &mut operands);
        if operands
            .iter()
            .any(|op| !g202_try_resolve(pass, decl_file, op))
        {
            pending.push((
                expr.pos().0 as u32,
                expr.end().0 as u32,
                format!("G202: {G202_WHAT}"),
            ));
            return;
        }
    }

    // 2. Without a SQL pattern in the declaration, a later mutation is not this
    //    rule's business.
    if !rhs
        .iter()
        .any(|e| sql_keyword_re().is_match(&g202_string_recursive(e)))
    {
        return;
    }

    // 3. `q += tainted` / `q = q + tainted`.
    //
    // Upstream narrows `filesToSearch` to the call's own file for a local
    // variable and to the package for a package-level one. Searching every
    // file is the same answer either way: an object is unique, so an
    // assignment whose left-hand side resolves to a *local* one cannot appear
    // outside the function that declares it.
    for f in files {
        let mut hit: Option<(u32, u32)> = None;
        preorder(NodeRef::File(f), |n| {
            if hit.is_some() {
                return false;
            }
            let NodeRef::AssignStmt(a) = n else {
                return true;
            };
            if a.lhs.len() != 1 || a.rhs.len() != 1 {
                return true;
            }
            let Expr::Ident(lhs) = &a.lhs[0] else {
                return true;
            };
            if code::object_of(pass, lhs) != Some(obj) {
                return true;
            }
            let appended = match a.tok {
                Some(Token::AddAssign) => &a.rhs[0],
                Some(Token::ASSIGN) => {
                    let Expr::BinaryExpr(be) = &a.rhs[0] else {
                        return true;
                    };
                    if be.op != Token::ADD {
                        return true;
                    }
                    let Expr::Ident(left) = &*be.x else {
                        return true;
                    };
                    if code::object_of(pass, left) != Some(obj) {
                        return true;
                    }
                    &*be.y
                }
                _ => return true,
            };
            if !g202_try_resolve(pass, f, appended) {
                // `ctx.NewIssue(found, …)` — the assignment statement, not the
                // appended expression.
                hit = Some((a.lhs[0].pos().0 as u32, a.rhs[0].end().0 as u32));
                return false;
            }
            true
        });
        if let Some((pos, end)) = hit {
            pending.push((pos, end, format!("G202: {G202_WHAT}")));
            return;
        }
    }
}

/// G202 — SQL string concatenation, the direct branch of upstream's
/// `sqlStrConcat.checkQuery`.
fn check_g202_call(pass: &Pass<'_>, file: &File, call: &CallExpr, pending: &mut Vec<(u32, u32, String)>) {
    let Some(query) = g202_query_arg(pass, file, call) else {
        return;
    };
    if !matches!(query, Expr::BinaryExpr(_)) {
        return;
    }
    let mut operands = Vec::new();
    binary_expr_operands(query, &mut operands);
    let Some(Expr::BasicLit(first)) = operands.first().copied() else {
        return;
    };
    let Some(text) = string_lit_from_expr(&Expr::BasicLit(first.clone())) else {
        return;
    };
    if !sql_keyword_re().is_match(&text) {
        return;
    }
    for op in &operands[1..] {
        if !g202_try_resolve(pass, file, op) {
            pending.push((query.pos().0 as u32, query.end().0 as u32, format!("G202: {G202_WHAT}")));
            return;
        }
    }
}

fn g122_sink_arg_indexes(pkg: &str, name: &str) -> Option<&'static [usize]> {
    match (pkg, name) {
        (
            "os",
            "Open" | "OpenFile" | "Create" | "WriteFile" | "ReadFile" | "Remove" | "RemoveAll"
            | "Mkdir" | "MkdirAll" | "Chmod" | "Chown" | "Lchown" | "Chtimes",
        ) => Some(&[0]),
        ("os", "Rename" | "Symlink" | "Link") => Some(&[0, 1]),
        ("io/ioutil", "ReadFile" | "WriteFile") => Some(&[0]),
        _ => None,
    }
}

fn g122_sink_pos(pass: &Pass<'_>, call: &CallExpr, path_param: &str) -> Option<u32> {
    // Package funcs only — `root.Remove(path)` (*os.Root) is the safe alternative.
    if !is_pkg_sel_call(pass, call) {
        return None;
    }
    let (pkg, name) = resolve_pkg_call(pass, call)?;
    let indexes = g122_sink_arg_indexes(&pkg, &name)?;
    for &idx in indexes {
        let Some(arg) = call.args.get(idx) else {
            continue;
        };
        if expr_mentions_ident_nonvariadic(pass, arg, path_param) {
            // `s.addIssue(instr.Pos())` on an `ssa.CallInstruction`, and
            // go/ssa sets a call's pos to the CallExpr's **Lparen**, not to
            // the callee. Same for G703 (taint's `call.Pos()`); the AST rules
            // in this file report the node instead.
            return Some(call.lparen.0 as u32);
        }
    }
    None
}

/// [`expr_mentions_ident`], except that it does not look inside the arguments
/// of a **variadic** call.
///
/// Upstream's `pathDependsOn` walks a call's `ssa.Call.Args`, and go/ssa packs a
/// variadic call's arguments into a slice first — `t1 = new [2]string; *… =
/// cleanPath; t5 = slice t1[:]; t6 = filepath.Join(t5...)` — so the one argument
/// it sees is an `*ssa.Slice`, which `pathDependsOn` has no case for. The chain
/// ends there. `os.Remove(filepath.Join(path, "sub"))` is therefore not a G122
/// for gosec, and `filepath.Clean(path)` is.
fn expr_mentions_ident_nonvariadic(pass: &Pass<'_>, expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::CallExpr(c) if call_is_variadic(pass, c) => false,
        Expr::CallExpr(c) => c
            .args
            .iter()
            .any(|a| expr_mentions_ident_nonvariadic(pass, a, name)),
        Expr::ParenExpr(p) => expr_mentions_ident_nonvariadic(pass, &p.x, name),
        Expr::BinaryExpr(b) => {
            expr_mentions_ident_nonvariadic(pass, &b.x, name)
                || expr_mentions_ident_nonvariadic(pass, &b.y, name)
        }
        Expr::UnaryExpr(u) => expr_mentions_ident_nonvariadic(pass, &u.x, name),
        Expr::StarExpr(st) => expr_mentions_ident_nonvariadic(pass, &st.x, name),
        other => expr_mentions_ident(other, name),
    }
}

/// Whether go/ssa packs this call's trailing arguments into a slice: the
/// callee is variadic (for a built-in, the signature go/types records for the
/// call — `append(s, x)` is `func([]T, ...T) []T`) and the call does not spread
/// with `...`, which passes the slice through as an ordinary argument.
fn call_is_variadic(pass: &Pass<'_>, call: &CallExpr) -> bool {
    if call.ellipsis.is_valid() {
        return false;
    }
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(tv) = info.types.get(&call.fun.id()) else {
        return false;
    };
    guff_types::signature::signature_variadic(&artifacts.types, tv.typ)
}

fn expr_mentions_ident(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Ident(id) => id.name == name,
        Expr::ParenExpr(p) => expr_mentions_ident(&p.x, name),
        Expr::CallExpr(c) => c.args.iter().any(|a| expr_mentions_ident(a, name)),
        Expr::BinaryExpr(b) => {
            expr_mentions_ident(&b.x, name) || expr_mentions_ident(&b.y, name)
        }
        Expr::SelectorExpr(s) => expr_mentions_ident(&s.x, name),
        Expr::IndexExpr(i) => {
            expr_mentions_ident(&i.x, name) || expr_mentions_ident(&i.index, name)
        }
        Expr::UnaryExpr(u) => expr_mentions_ident(&u.x, name),
        Expr::StarExpr(s) => expr_mentions_ident(&s.x, name),
        Expr::SliceExpr(s) => {
            expr_mentions_ident(&s.x, name)
                || s.low.as_ref().is_some_and(|e| expr_mentions_ident(e, name))
                || s.high.as_ref().is_some_and(|e| expr_mentions_ident(e, name))
                || s.max.as_ref().is_some_and(|e| expr_mentions_ident(e, name))
        }
        _ => false,
    }
}

/// Resolve `(package_path, func_or_type_name)` for a call / conversion.
/// The `(selector, ident)` pair gosec's `CallList.ContainsPkgCallExpr` matches
/// a rule against — which is **not** the declaring package of the callee.
///
/// `GetCallInfo` answers with the *syntax*: a call whose receiver is an
/// identifier bound to a package gives `("rand", "Int")`, and everything else —
/// a variable, a field, a nested selector — gives the receiver's *type string*,
/// `"*math/rand.Rand"`. `ContainsPkgCallExpr` then resolves the first form
/// through the file's imports and looks it up; the second contains a `.`, so it
/// is used verbatim as the key and matches only a rule that registered a type
/// (only G110 does, through a different matcher).
///
/// So `rand.Int()` is a G404 finding and `r.r.Int()` — a method on a
/// `*rand.Rand` — is not, however clearly it is the same package's `Int`.
/// Resolving the callee's package instead reported four of those on coredns,
/// including the two in its own `plugin/pkg/rand` wrapper. `is_pkg_sel_call`
/// had already been bolted onto G107 and G114 for one observed false positive
/// each; this is the same rule, applied where upstream applies it.
fn resolve_pkg_qualified_call(pass: &Pass<'_>, call: &CallExpr) -> Option<(String, String)> {
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return None;
    };
    let Expr::Ident(pkg_ident) = sel.x.as_ref() else {
        return None;
    };
    let path = imported_pkg_path(pass, pkg_ident)?;
    Some((path, sel.sel.name.clone()))
}

/// Resolve `(declaring_package_path, name)` for a call — the *callee's* package,
/// which is what upstream's **SSA** analyzers ask for (`callee.Pkg.Pkg.Path()`).
///
/// This is the wrong question for every `ContainsPkgCallExpr` rule: those match
/// the receiver's *syntax*, so `root.Open(p)` on an `*os.Root` is not `os.Open`
/// and a dot-imported `Open(p)` is not `os.Open` either. Use
/// [`resolve_pkg_qualified_call`] there. The rule still asking this question is
/// G122 (upstream `analyzers/walk_symlink_race.go`).
fn resolve_pkg_call(pass: &Pass<'_>, call: &CallExpr) -> Option<(String, String)> {
    if let Some(fq) = code::call_name(pass, &call.fun) {
        if let Some((pkg, name)) = split_fq_name(&fq) {
            return Some((cut_vendor(pkg).to_string(), name.to_string()));
        }
    }

    let Expr::SelectorExpr(sel) = &*call.fun else {
        return None;
    };

    // TypeName conversion (e.g. `unsafe.Pointer(x)`): Uses of Sel may be a type.
    if let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref()) {
        if let Some(&obj) = info.uses.get(&sel.sel.id) {
            if let Some(pkg_id) = obj.pkg(&artifacts.objects) {
                let path = cut_vendor(artifacts.packages.get(pkg_id).path()).to_string();
                if !path.is_empty() {
                    return Some((path, sel.sel.name.clone()));
                }
            }
        }
    }

    let Expr::Ident(pkg_ident) = sel.x.as_ref() else {
        return None;
    };
    let pkg_path = imported_pkg_path(pass, pkg_ident)?;
    Some((pkg_path, sel.sel.name.clone()))
}

fn bind_all_pattern() -> &'static Regex {
    // gosec v2.30.0: `^(0\.0\.0\.0|\[::\]|:).*$` (escaped dots, plus `[::]`).
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(0\.0\.0\.0|\[::\]|:).*$").expect("G102 pattern"))
}

fn g303_tmp_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(G303_TMP_PATTERN).expect("G303 tmp pattern"))
}

fn object_of(pass: &Pass<'_>, ident: &Ident) -> Option<ObjectId> {
    let info = pass.types_info()?;
    if let Some(obj) = info.defs.get(&ident.id).copied().flatten() {
        return Some(obj);
    }
    info.uses.get(&ident.id).copied()
}

/// G101 tuning resolved for one run (`linters.settings.gosec.config.G101`).
///
/// Holds the compiled name pattern so the regex is built once per package
/// rather than per candidate identifier.
struct G101Rt {
    name_pattern: Regex,
    ignore_entropy: bool,
    entropy_threshold: f64,
    per_char_threshold: f64,
    truncate: usize,
    min_entropy_length: usize,
}

impl G101Rt {
    fn new(opts: &crate::options::G101Options) -> Self {
        // An invalid user pattern falls back to the upstream default rather
        // than killing the run; upstream would panic in `regexp.MustCompile`,
        // but a linter that still reports the other 30 rules is more useful.
        let name_pattern = Regex::new(&opts.pattern)
            .unwrap_or_else(|_| Regex::new(G101_NAME_PATTERN).expect("G101 default name pattern"));
        Self {
            name_pattern,
            ignore_entropy: opts.ignore_entropy,
            entropy_threshold: opts.entropy_threshold,
            per_char_threshold: opts.per_char_threshold,
            truncate: opts.truncate,
            min_entropy_length: opts.min_entropy_length,
        }
    }

    fn cred_name_match(&self, name: &str) -> bool {
        self.name_pattern.is_match(name)
    }

    /// Upstream gates every G101 report on `ignoreEntropy || isHighEntropyString`.
    fn entropy_ok(&self, s: &str) -> bool {
        self.ignore_entropy || self.is_high_entropy_string(s)
    }

    fn is_high_entropy_string(&self, s: &str) -> bool {
        if s.len() < self.min_entropy_length {
            return false;
        }
        // Empty is zero bits, which an `entropy_threshold` of 0 accepts.
        let truncated = truncate_bytes(s, self.truncate);
        let total = crate::zxcvbn::entropy(truncated);
        let per_char = total / truncated.len() as f64;
        total >= self.entropy_threshold
            || (total >= self.entropy_threshold / 2.0 && per_char >= self.per_char_threshold)
    }

    fn is_secret_pattern(&self, s: &str) -> Option<&'static str> {
        if s.len() < self.min_entropy_length {
            return None;
        }
        for (i, re) in g101_secret_regexes().iter().enumerate() {
            if re.1.is_match(s) {
                return Some(G101_SECRET_PATTERNS[i].name);
            }
        }
        None
    }
}

fn g101_secret_regexes() -> &'static [(String, Regex)] {
    static RE: OnceLock<Vec<(String, Regex)>> = OnceLock::new();
    RE.get_or_init(|| {
        G101_SECRET_PATTERNS
            .iter()
            .map(|p| {
                (
                    p.name.to_string(),
                    Regex::new(p.re).unwrap_or_else(|e| panic!("G101 pattern {}: {e}", p.name)),
                )
            })
            .collect()
    })
}

/// `truncate(s, n)`: the first `n` **bytes**, as gosec takes them.
///
/// Go slices bytes and does not care whether the cut lands inside a character;
/// `&str` does, so a cut that would split one steps back to the boundary. Only
/// a credential whose first 16 bytes contain a multi-byte character can tell
/// the difference, and the entropy either side of it stays on the same side of
/// gosec's thresholds (measured over 20k corpus strings: 4 differ in value,
/// none in verdict).
fn truncate_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut end = n;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn report_g101(
    pending: &mut Vec<(u32, u32, String)>,
    pos: u32,
    end: u32,
    pattern_name: Option<&str>,
) {
    let msg = match pattern_name {
        Some(p) => format!("G101: {G101_WHAT}: {p}"),
        None => format!("G101: {G101_WHAT}"),
    };
    pending.push((pos, end, msg));
}

fn check_cred_value(
    rt: &G101Rt,
    pending: &mut Vec<(u32, u32, String)>,
    pos: u32,
    end: u32,
    name_matched: bool,
    value: &str,
) -> bool {
    if name_matched {
        if rt.entropy_ok(value) {
            report_g101(pending, pos, end, None);
            return true;
        }
    } else if rt.entropy_ok(value) {
        if let Some(pattern) = rt.is_secret_pattern(value) {
            report_g101(pending, pos, end, Some(pattern));
            return true;
        }
    }
    false
}

/// `ast.Node.Pos()` for the three node kinds this file reports but that guff's
/// AST only exposes as structs (the `pos()` methods live on the `Expr` / `Stmt`
/// / `Spec` enums). gosec's `NewIssue(node, …)` takes `node.Pos()`, so getting
/// these wrong shows up as a column diff and nothing else.
fn assign_pos(assign: &AssignStmt) -> u32 {
    assign
        .lhs
        .first()
        .map(|e| e.pos())
        .unwrap_or(assign.tok_pos)
        .0 as u32
}

fn composite_lit_pos(lit: &CompositeLit) -> u32 {
    lit.ty.as_ref().map(|t| t.pos()).unwrap_or(lit.lbrace).0 as u32
}

fn import_spec_pos(imp: &ImportSpec) -> u32 {
    imp.name
        .as_ref()
        .map(|n| n.pos())
        .unwrap_or(imp.path.value_pos)
        .0 as u32
}

/// Upstream reports `assign` — `AssignStmt.Pos()`, i.e. the first LHS operand,
/// not the `=`/`:=` token.
fn check_g101_assign(rt: &G101Rt, assign: &AssignStmt, pending: &mut Vec<(u32, u32, String)>) {
    for lhs in &assign.lhs {
        let Expr::Ident(ident) = lhs else {
            continue;
        };
        let name_matched = rt.cred_name_match(&ident.name);
        if name_matched {
            for rhs in &assign.rhs {
                if let Some(val) = string_lit_from_expr(rhs) {
                    if check_cred_value(rt, pending, assign_pos(assign), node_end(NodeRef::AssignStmt(assign)).0 as u32, true, &val) {
                        return;
                    }
                }
            }
        }
        for rhs in &assign.rhs {
            if let Some(val) = string_lit_from_expr(rhs) {
                if check_cred_value(rt, pending, assign_pos(assign), node_end(NodeRef::AssignStmt(assign)).0 as u32, false, &val) {
                    return;
                }
            }
        }
    }
}

fn check_g101_value_spec(rt: &G101Rt, spec: &ValueSpec, pending: &mut Vec<(u32, u32, String)>) {
    let pos = spec.names.first().map(|n| n.pos().0 as u32).unwrap_or(0);
    let end = node_end(NodeRef::ValueSpec(spec)).0 as u32;
    for (index, ident) in spec.names.iter().enumerate() {
        if !rt.cred_name_match(&ident.name) || spec.values.is_empty() {
            continue;
        }
        let idx = if index < spec.values.len() {
            index
        } else {
            spec.values.len() - 1
        };
        if let Some(val) = string_lit_from_expr(&spec.values[idx]) {
            if check_cred_value(rt, pending, pos, end, true, &val) {
                return;
            }
        }
    }
    for value in &spec.values {
        if let Some(val) = string_lit_from_expr(value) {
            if check_cred_value(rt, pending, pos, end, false, &val) {
                return;
            }
        }
    }
}

fn check_g101_equality(rt: &G101Rt, bin: &BinaryExpr, pending: &mut Vec<(u32, u32, String)>) {
    if bin.op != Token::EQL && bin.op != Token::NEQ {
        return;
    }
    // `ctx.NewIssue(binaryExpr, …)`: a BinaryExpr's `Pos()` is `X.Pos()`, so
    // `password == "…"` is reported on the `password`, not on the `==`.
    let pos = bin.x.pos().0 as u32;
    let end = bin.y.end().0 as u32;

    let (ident, value_node) = match (bin.x.as_ref(), bin.y.as_ref()) {
        (Expr::Ident(id), other) => (Some(id), other),
        (other, Expr::Ident(id)) => (Some(id), other),
        _ => (None, bin.y.as_ref()),
    };
    if let Some(ident) = ident {
        if rt.cred_name_match(&ident.name) {
            if let Some(val) = string_lit_from_expr(value_node) {
                if check_cred_value(rt, pending, pos, end, true, &val) {
                    return;
                }
            }
        }
    }

    let lit = match (bin.x.as_ref(), bin.y.as_ref()) {
        (Expr::BasicLit(lit), _) if lit.kind == Some(Token::STRING) => Some(lit),
        (_, Expr::BasicLit(lit)) if lit.kind == Some(Token::STRING) => Some(lit),
        _ => None,
    };
    if let Some(lit) = lit {
        if let Some(val) = unquote_string_lit(&lit.value) {
            if check_cred_value(rt, pending, pos, end, false, &val) {
                return;
            }
        }
    }
}

fn check_g101_composite(rt: &G101Rt, lit: &CompositeLit, pending: &mut Vec<(u32, u32, String)>) {
    // `ctx.NewIssue(lit, …)`, and `CompositeLit.Pos()` is `Type.Pos()` when the
    // type is written — `&corev1api.SecretVolumeSource{…}` reports at the `S`,
    // not at the `{` four columns further on. `composite_lit_pos` is the same
    // helper G112 already uses.
    let pos = composite_lit_pos(lit);
    let end = lit.rbrace.0 as u32;
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        let mut matched_key = false;
        if let Expr::Ident(id) = kv.key.as_ref() {
            if rt.cred_name_match(&id.name) {
                matched_key = true;
            }
        }
        if let Some(key_str) = string_lit_from_expr(kv.key.as_ref()) {
            if rt.cred_name_match(&key_str) {
                matched_key = true;
            }
        }
        if matched_key {
            if let Some(val) = string_lit_from_expr(kv.value.as_ref()) {
                if check_cred_value(rt, pending, pos, end, true, &val) {
                    return;
                }
            }
        }
        if let Some(val) = string_lit_from_expr(kv.value.as_ref()) {
            if check_cred_value(rt, pending, pos, end, false, &val) {
                return;
            }
        }
    }
}

fn check_g101(
    pass: &Pass<'_>,
    enabled: &HashSet<&'static str>,
    opts: &GosecOptions,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !enabled.contains("G101") {
        return;
    }
    let rt = G101Rt::new(&opts.g101);
    for file in pass.files() {
        preorder(NodeRef::File(file), |n| {
            match n {
                NodeRef::AssignStmt(a) => check_g101_assign(&rt, a, pending),
                NodeRef::ValueSpec(v) => check_g101_value_spec(&rt, v, pending),
                NodeRef::BinaryExpr(b) => check_g101_equality(&rt, b, pending),
                NodeRef::CompositeLit(c) => check_g101_composite(&rt, c, pending),
                _ => {}
            }
            true
        });
    }
}

fn string_lit_from_expr(expr: &Expr) -> Option<String> {
    match expr {
        Expr::BasicLit(lit) if lit.kind == Some(Token::STRING) => unquote_string_lit(&lit.value),
        _ => None,
    }
}

fn is_resolvable_literal(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::BasicLit(lit)
            if matches!(
                lit.kind,
                Some(Token::STRING | Token::CHAR | Token::INT | Token::FLOAT | Token::IMAG)
            )
    )
}

/// `Info.Types[expr].Value`: the constant value go/types recorded for `expr`
/// (named, typed, parenthesized, converted and other-package constants, and
/// constant expressions), or `None` for a non-constant or an unrecorded one.
fn const_value<'p>(pass: &'p Pass<'_>, expr: &Expr) -> Option<&'p guff_constant::Value> {
    pass.types_info()?.types.get(&expr.id())?.val.as_ref()
}

/// gosec v2.30.0 `fileModeValue`: an integer constant from go/types first
/// (`constant.Int64Val`, so an inexact value is not a mode), then `GetInt`.
fn file_mode_value(pass: &Pass<'_>, expr: &Expr) -> Option<i64> {
    if let Some(val) = const_value(pass, expr) {
        if val.kind() == guff_constant::Kind::Int {
            let (n, exact) = guff_constant::int64_val(val);
            return exact.then_some(n);
        }
    }
    get_int(expr)
}

/// `Info.Types[expr].Value` when it is a String constant (gosec v2.30.0
/// `listenAddressValues` / `tempPathValue`).
fn const_string_value(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    let val = const_value(pass, expr)?;
    (val.kind() == guff_constant::Kind::String).then(|| guff_constant::string_val_lossy(val))
}

/// Upstream `gosec.GetInt`: parse `ast.BasicLit` INT with base 0 (`0o755`, `0755`, `493`).
fn get_int(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::BasicLit(lit) if lit.kind == Some(Token::INT) => parse_go_int_lit(&lit.value),
        _ => None,
    }
}

fn parse_go_int_lit(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // Go allows underscores in numeric literals; strip them.
    let cleaned: String = s.chars().filter(|&c| c != '_').collect();
    if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        return i64::from_str_radix(hex, 16).ok();
    }
    if let Some(bin) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        return i64::from_str_radix(bin, 2).ok();
    }
    if let Some(oct) = cleaned
        .strip_prefix("0o")
        .or_else(|| cleaned.strip_prefix("0O"))
    {
        return i64::from_str_radix(oct, 8).ok();
    }
    // Legacy octal: leading 0 with only octal digits (not a single "0").
    if cleaned.len() > 1
        && cleaned.starts_with('0')
        && cleaned.chars().all(|c| matches!(c, '0'..='7'))
    {
        return i64::from_str_radix(&cleaned, 8).ok();
    }
    cleaned.parse::<i64>().ok()
}

fn mode_is_subset(subset: i64, superset: i64) -> bool {
    (subset | superset) == superset
}

/// Upstream `isOsPerm`: `os.ModePerm` always fails the permission check.
fn is_os_mode_perm(expr: &Expr) -> bool {
    let Expr::SelectorExpr(sel) = expr else {
        return false;
    };
    let Expr::Ident(x) = sel.x.as_ref() else {
        return false;
    };
    x.name == "os" && sel.sel.name == "ModePerm"
}

fn format_octal_mode(mode: i64) -> String {
    // Match Go `%#o` for these masks: leading 0 + octal digits.
    format!("0{mode:o}")
}

fn type_name_of(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let tav = info.types.get(&expr.id())?;
    Some(type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        tav.typ,
        None,
    ))
}

fn is_tls_config_type_name(name: &str) -> bool {
    let bare = name.strip_prefix('*').unwrap_or(name);
    bare == "crypto/tls.Config"
}

/// Upstream G402 `requiredType` is exactly `crypto/tls.Config`. gosec v2.30.0
/// (golangci-lint 2.16.0) takes the pointer's element first
/// (`if ptr, ok := actualType.(*types.Pointer); ok { actualType = ptr.Elem() }`),
/// so assignments through `*tls.Config` — the common `cfg := new(tls.Config)`
/// and `cfg := &tls.Config{}` cases — are matched too. One level only.
///
fn is_tls_config_assign_type_name(name: &str) -> bool {
    name.strip_prefix('*').unwrap_or(name) == "crypto/tls.Config"
}

fn is_http_server_type_name(name: &str) -> bool {
    let bare = name.strip_prefix('*').unwrap_or(name);
    bare == "net/http.Server"
}


/// `pkg.Func(...)` where `pkg` is an import name (PkgName), not a method recv.
fn is_pkg_sel_call(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return false;
    };
    let Expr::Ident(id) = sel.x.as_ref() else {
        return false;
    };
    imported_pkg_path(pass, id).is_some()
}

/// True when a `#nosec` / `//nosec` / `gosec:disable` suppresses `rule`.
///
/// Matches gosec CommentMap association: same-line trailing comments, and a
/// short preceding comment block (e.g. `// #nosec G124` one or two lines above).
///
/// Uses in-memory [`Package::source_bytes`] — never re-reads the filesystem
/// (cold-wall sensitive; production parses without `PARSE_COMMENTS`).
/// The line ranges a `#nosec` directive suppresses, per file.
///
/// Upstream builds an `ast.CommentMap` and asks it which node each comment
/// belongs to, then records **that node's line range** as ignored
/// (`analyzer.go`'s `ignores.add` / `ignores.get`). So a directive written
/// *inside* a composite literal covers the whole literal, including the
/// position the finding is reported at — which is the literal's own `Pos()`,
/// several lines above the comment.
///
/// velero's `pkg/install/daemonset.go` is exactly that:
///
/// ```go
/// Secret: &corev1api.SecretVolumeSource{        // ← G101 is reported here
///     DefaultMode: ptr.To(int32(0444)),
///     // #nosec G101 -- a Secret resource name, not a credential
///     SecretName: "cloud-credentials",
/// },
/// ```
///
/// Looking only *backwards* from the reported line, as the fallback below
/// does, never sees it.
#[derive(Default)]
struct NosecRanges {
    /// (file, first line, last line, directive args)
    ranges: Vec<(String, i64, i64, String)>,
}

impl NosecRanges {
    /// Reparse each file for comments — the shared load drops them — build the
    /// comment map against that tree, and record the line range of every node a
    /// `#nosec` attaches to. Line numbers are the same in both parses because
    /// the bytes are.
    fn build(pass: &Pass<'_>, nosec: &crate::options::GosecNosecOptions) -> Self {
        use guff::commentmap::{new_comment_map, node_end, node_pos};
        use guff::parser::{parse_file, PARSE_COMMENTS};
        use guff::position::FileSet;

        let mut out = NosecRanges::default();
        // `ignoreNosec`: every directive is ignored.
        if nosec.ignore_nosec() {
            return out;
        }
        let tags = [nosec.default_tag(), nosec.alternative_tag()];
        for (index, path) in pass.pkg().compiled_go_files.iter().enumerate() {
            let owned;
            let src: &[u8] = match pass.pkg().source_bytes(index) {
                Some(b) => b,
                None => match std::fs::read(path) {
                    Ok(b) => {
                        owned = b;
                        &owned
                    }
                    Err(_) => continue,
                },
            };
            // Cheap filter: almost no file carries a directive, and the
            // reparse below is the expensive part.
            //
            // Both spellings, because `gosec:disable` does **not** contain
            // `nosec`. Screening on `nosec` alone made a file whose only
            // suppression is the directive form invisible — grafana/tempo's
            // `modules/livestore/live_store_background.go:270` carries
            // `//gosec:disable G404 — It doesn't require strong randomness`
            // and nothing else, and guff reported the G404 anyway.
            let tag_names = tags.iter().map(|t| t.trim_start_matches('#').as_bytes());
            if !tag_names.into_iter().any(|t| contains_bytes(src, t))
                && !contains_bytes(src, b"gosec:disable")
            {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let rfset = FileSet::new();
            let Ok(rfile) = parse_file(&rfset, name, src, PARSE_COMMENTS) else {
                continue;
            };
            let cmap = new_comment_map(&rfset, NodeRef::File(&rfile), &rfile.comments);
            let mut ranges: Vec<(i64, i64, String)> = Vec::new();
            preorder(NodeRef::File(&rfile), |n| {
                let Some(groups) = cmap.get(n) else {
                    return true;
                };
                for group in groups {
                    let Some(first) = group.list.first() else {
                        continue;
                    };
                    let Some(args) = find_nosec_directive(group, &tags) else {
                        continue;
                    };
                    if !directive_is_valid(&args, nosec) {
                        continue;
                    }
                    // `updateIgnoredRulesForNode`: the recorded range is the
                    // union of the node's and the comment group's, so a
                    // directive that trails the node it belongs to still
                    // covers its own line.
                    let mut start = node_pos(n);
                    let mut end = node_end(n);
                    if first.pos() < start {
                        start = first.pos();
                    }
                    let group_end = group.list.last().map(|c| c.end()).unwrap_or(end);
                    if group_end > end {
                        end = group_end;
                    }
                    ranges.push((
                        rfset.position(start).line,
                        rfset.position(end).line,
                        args,
                    ));
                }
                true
            });
            for (start, end, text) in ranges {
                out.ranges.push((name.to_string(), start, end, text));
            }
        }
        out
    }

    /// `ignores.get`: the recorded range and the issue's own range match when
    /// either contains the other. The second half is what makes velero work —
    /// the directive sits *inside* the composite literal the finding is
    /// reported on, so the issue's range is the wider of the two.
    fn suppresses(&self, file: &str, start: i64, end: i64, rule: &str) -> bool {
        self.ranges.iter().any(|(f, ig_start, ig_end, text)| {
            (f == file || same_basename(f, file))
                && ((*ig_start <= start && *ig_end >= end)
                    || (start <= *ig_start && end >= *ig_end))
                && directive_suppresses(text, rule)
        })
    }
}

fn same_basename(a: &str, b: &str) -> bool {
    std::path::Path::new(a).file_name() == std::path::Path::new(b).file_name()
}

/// `findNoSecTag`: the tag counts only at the very start of the group's text
/// or at the start of one of its lines. A prose mention such as
/// "a `#nosec` comment suppresses …" is not a directive — which is why this is
/// a substring search with a position test rather than `contains`.
fn find_nosec_tag<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(rest) = text.strip_prefix(tag) {
        return Some(rest);
    }
    let idx = text.find(tag).filter(|i| *i > 0)?;
    for (i, b) in text.as_bytes()[..idx].iter().enumerate().rev() {
        let _ = i;
        if *b == b'\n' {
            return Some(&text[idx + tag.len()..]);
        }
        if *b != b' ' && *b != b'\t' {
            break;
        }
    }
    None
}

/// `findNoSecDirective`: `#nosec` anywhere the tag rule allows, or a
/// `//gosec:disable` comment. The latter is checked over the raw comments
/// because `CommentGroup.Text()` drops directive-shaped lines.
fn find_nosec_directive(group: &guff::ast::CommentGroup, tags: &[String; 2]) -> Option<String> {
    let text = group.text();
    for tag in tags {
        if let Some(args) = find_nosec_tag(&text, tag) {
            return Some(args.to_string());
        }
    }
    for c in &group.list {
        if let Some(after) = c.text.strip_prefix(GOSEC_DISABLE_PREFIX) {
            if after.is_empty() || after.starts_with(' ') {
                return Some(after.trim().to_string());
            }
        }
    }
    None
}

/// `nosec-require-rules` / `nosec-require-justification`: a directive that
/// names no rule, or gives no `-- reason`, is reported as invalid upstream
/// (an analyzer error golangci-lint does not show) and suppresses nothing.
fn directive_is_valid(args: &str, nosec: &crate::options::GosecNosecOptions) -> bool {
    let (rules, justification) = match args.find("--") {
        Some(idx) => (&args[..idx], Some(args[idx + 2..].trim_start_matches('-').trim())),
        None => (args, None),
    };
    let directive = rules.trim();
    let names_rule = directive != "block" && {
        let b = directive.as_bytes();
        (0..b.len()).any(|i| {
            b[i] == b'G' && i + 4 <= b.len() && b[i + 1..i + 4].iter().all(|c| c.is_ascii_digit())
        })
    };
    if nosec.require_rules && !names_rule {
        return false;
    }
    if nosec.require_justification && justification.is_none_or(str::is_empty) {
        return false;
    }
    true
}

/// The rule-id half of `astVisitor.ignore`: strip the `-- justification`,
/// then scan for `G` followed by exactly three digits. An empty directive —
/// including one that is empty only because everything after it was a
/// justification — suppresses *every* rule.
fn directive_suppresses(args: &str, rule: &str) -> bool {
    let mut args = args;
    if let Some(idx) = args.find("--") {
        args = &args[..idx];
    }
    let directive = args.trim();
    if directive.is_empty() || directive == "block" {
        return true;
    }
    let bytes = directive.as_bytes();
    let mut found_any = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'G' && i + 4 <= bytes.len() {
            let id = &directive[i..i + 4];
            if id.as_bytes()[1..4].iter().all(|b| b.is_ascii_digit()) {
                found_any = true;
                if id == rule {
                    return true;
                }
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    // `#nosec somethingElse` names no rule at all, and upstream falls back to
    // "all rules" (`if len(ignores) == 0`).
    !found_any
}

/// `bytes.Contains`, for the directive screen above.
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    memchr::memmem::find(haystack, needle).is_some()
}

const GOSEC_DISABLE_PREFIX: &str = "//gosec:disable";

/// `goodCiphers` of `NewIntermediateTLSCheck`, which is the constructor
/// `rulelist.go` gives G402. The other two tables in `tls_config.go` (Modern,
/// Old) belong to rules golangci-lint does not run.
const G402_GOOD_CIPHERS: &[&str] = &[
    "TLS_AES_128_GCM_SHA256",
    "TLS_AES_256_GCM_SHA384",
    "TLS_CHACHA20_POLY1305_SHA256",
    "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256",
    "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256",
    "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384",
    "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384",
    "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305",
    "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256",
    "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305",
    "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256",
    "TLS_DHE_RSA_WITH_AES_128_GCM_SHA256",
    "TLS_DHE_RSA_WITH_AES_256_GCM_SHA384",
];

/// `MinVersion` / `MaxVersion` of `NewIntermediateTLSCheck` (`tls_config.go`):
/// TLS 1.2 and TLS 1.3.
const G402_MIN_VERSION: i64 = 0x0303;
const G402_MAX_VERSION: i64 = 0x0304;

/// gosec v2.30.0 `tlsVersionMap`. Any other `tls.` name (`VersionSSL30`)
/// maps to 0, i.e. unresolved.
fn g402_map_version(name: &str) -> i64 {
    match name {
        "VersionTLS10" => 0x0301,
        "VersionTLS11" => 0x0302,
        "VersionTLS12" => 0x0303,
        "VersionTLS13" => 0x0304,
        _ => 0,
    }
}

/// The per-`Match` state of upstream's `insecureConfigTLS`
/// (`actualMinVersion`, `minVersionSet`, …), reset after every node.
#[derive(Default)]
struct G402Versions {
    min: i64,
    max: i64,
    min_set: bool,
    max_set: bool,
}

/// What the G402 helpers need besides the node: types, the package's files
/// (`findDefinition` searches the file that holds the object), and the file
/// being walked (`GetImportPath` reads *its* imports, by name).
struct G402Ctx<'p, 'a> {
    pass: &'p Pass<'a>,
    files: &'a [File],
    file: &'a File,
    /// `isSafeDefault`: `gosec.GoVersion()` is Go 1.18 or later.
    safe_default: bool,
}

impl G402Ctx<'_, '_> {
    /// gosec `GetImportPath(x.Name, c) == "crypto/tls"`: the current file's
    /// imports by name (an alias, or the path's last segment), not the
    /// identifier's object.
    fn is_tls_import_name(&self, name: &str) -> bool {
        self.file.imports.iter().any(|imp| {
            // `TrackImport` trims `"` only: a backquoted path keeps its
            // quotes and never names `crypto/tls`.
            let path = imp.path.value.trim_matches('"');
            let imported = match &imp.name {
                Some(n) if n.name == "_" => return false,
                Some(n) => n.name.as_str(),
                None => gosec_import_name(path),
            };
            imported == name && path == "crypto/tls"
        })
    }

    /// `tls.VersionTLSxx` → its value; anything else → `None`.
    fn tls_version_selector(&self, expr: &Expr) -> Option<i64> {
        let Expr::SelectorExpr(se) = expr else {
            return None;
        };
        let Expr::Ident(x) = se.x.as_ref() else {
            return None;
        };
        self.is_tls_import_name(&x.name)
            .then(|| g402_map_version(&se.sel.name))
    }

    /// gosec v2.30.0 `findDefinition`: walk the file holding `obj` and take
    /// the first `ValueSpec` name or assignment left-hand identifier declared
    /// at `obj.Pos()`, provided it has an initializer at the same index
    /// (`a, b := f()` gives `b` none). Whatever the assignment's token is.
    fn find_definition(&self, id: &Ident) -> Option<&Expr> {
        let obj = object_of(self.pass, id)?;
        let artifacts = self.pass.pkg().type_artifacts.as_ref()?;
        let pos = obj.pos(&artifacts.objects);
        if pos == 0 {
            return None;
        }
        let file = g202_file_at(self.files, pos)?;
        let mut init: Option<&Expr> = None;
        preorder(NodeRef::File(file), |n| {
            if init.is_some() {
                return false;
            }
            match n {
                NodeRef::ValueSpec(spec) => {
                    for (i, name) in spec.names.iter().enumerate() {
                        if name.pos().0 as u32 == pos && i < spec.values.len() {
                            init = Some(&spec.values[i]);
                            return false;
                        }
                    }
                }
                NodeRef::AssignStmt(a) => {
                    for (i, lhs) in a.lhs.iter().enumerate() {
                        if ident_pos_is(lhs, pos) && i < a.rhs.len() {
                            init = Some(&a.rhs[i]);
                            return false;
                        }
                    }
                }
                _ => {}
            }
            true
        });
        init
    }

    /// gosec v2.30.0 `resolveTLSVersion`: an integer literal, a
    /// `tls.VersionTLSxx` selector, or an identifier whose initializer is one
    /// of those two. 0 is "unresolved" (no parentheses, conversions, or
    /// constant folding).
    fn resolve_version(&self, expr: &Expr) -> i64 {
        if let Some(v) = get_int(expr) {
            return v;
        }
        if let Some(v) = self.tls_version_selector(expr) {
            return v;
        }
        if let Expr::Ident(id) = expr {
            if let Some(init) = self.find_definition(id) {
                if let Some(v) = get_int(init) {
                    return v;
                }
                if let Some(v) = self.tls_version_selector(init) {
                    return v;
                }
            }
        }
        0
    }

    /// gosec v2.30.0 `resolveBoolConst`: `true` / `false` by name, one `!`
    /// applied to either, or an identifier whose initializer is one of those.
    /// No parentheses and no second `!` (`!!true` is unknown).
    fn resolve_bool(&self, expr: &Expr) -> Option<bool> {
        fn literal(expr: &Expr) -> Option<bool> {
            match expr {
                Expr::Ident(id) if id.name == "true" => Some(true),
                Expr::Ident(id) if id.name == "false" => Some(false),
                Expr::UnaryExpr(u) if u.op == Token::NOT => match u.x.as_ref() {
                    Expr::Ident(op) if op.name == "true" => Some(false),
                    Expr::Ident(op) if op.name == "false" => Some(true),
                    _ => None,
                },
                _ => None,
            }
        }
        if let Some(v) = literal(expr) {
            return Some(v);
        }
        let Expr::Ident(id) = expr else {
            return None;
        };
        literal(self.find_definition(id)?)
    }

    /// gosec v2.30.0 `processTLSConfVal`: the finding one `tls.Config` field
    /// makes, or `None`; MinVersion / MaxVersion only record into `versions`.
    ///
    /// An `Option` rather than a push: `Match` returns the **first** issue a
    /// composite literal produces and stops, so a config that sets both
    /// `InsecureSkipVerify` and a weak cipher is one finding, not two (and
    /// the version check never runs).
    fn field(&self, field: &str, value: &Expr, versions: &mut G402Versions) -> Option<(u32, u32, String)> {
        let value_pos = value.pos().0 as u32;
        let at_value = |msg: &str| Some((value_pos, value_pos, format!("G402: {msg}")));
        match field {
            "InsecureSkipVerify" => match self.resolve_bool(value) {
                Some(true) => at_value("TLS InsecureSkipVerify set to true."),
                None => at_value("TLS InsecureSkipVerify may be set to true."),
                Some(false) => None,
            },
            "PreferServerCipherSuites" => match self.resolve_bool(value) {
                Some(false) => at_value("TLS PreferServerCipherSuites set to false."),
                None => at_value("TLS PreferServerCipherSuites may be set to false."),
                Some(true) => None,
            },
            "MinVersion" => {
                versions.min_set = true;
                versions.min = self.resolve_version(value);
                None
            }
            "MaxVersion" => {
                versions.max_set = true;
                versions.max = self.resolve_version(value);
                None
            }
            // `CipherSuites: []uint16{tls.X, …}` — the *name* of each selector, and
            // the first one that is not on the list. Nothing resolves here: an
            // element that is not a selector (a constant, a variable, a spread) is
            // skipped rather than reported.
            "CipherSuites" => {
                let Expr::CompositeLit(ciphers) = value else {
                    return None;
                };
                for elt in &ciphers.elts {
                    let Expr::SelectorExpr(sel) = elt else {
                        continue;
                    };
                    if !G402_GOOD_CIPHERS.contains(&sel.sel.name.as_str()) {
                        let pos = sel.x.pos().0 as u32;
                        return Some((
                            pos,
                            pos,
                            format!("G402: TLS Bad Cipher Suite: {}", sel.sel.name),
                        ));
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// gosec v2.30.0 `checkVersion`, reported at the literal or the assignment.
///
/// MinVersion 0 (also: unresolved) returns before MaxVersion is looked at
/// when `isSafeDefault` holds: upstream reads it as Go 1.18+'s TLS 1.2
/// default. Below Go 1.18 (`run.go`, else the main go.mod's toolchain / go
/// line — see `gosec_g601`), 0 is "too low" like any other value.
/// `checkVersion` reports on `n`, the whole composite literal or assignment,
/// so the issue's `Line` (`#nosec` range, `LineRange`) is the node's span.
fn g402_check_version(
    v: &G402Versions,
    safe_default: bool,
    pos: u32,
    end: u32,
) -> Option<(u32, u32, String)> {
    if v.min_set && v.min < G402_MIN_VERSION {
        if v.min == 0 && safe_default {
            return None;
        }
        return Some((pos, end, "G402: TLS MinVersion too low.".to_string()));
    }
    if v.max_set && v.max != 0 && v.max < G402_MAX_VERSION {
        return Some((pos, end, "G402: TLS MaxVersion too low.".to_string()));
    }
    None
}

fn check_g402_composite(
    ctx: &G402Ctx<'_, '_>,
    lit: &CompositeLit,
    enabled: &HashSet<&'static str>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !enabled.contains("G402") {
        return;
    }
    let Some(ty) = lit.ty.as_ref() else {
        return;
    };
    let is_tls_config = match type_name_of(ctx.pass, ty) {
        Some(name) => is_tls_config_type_name(&name),
        // AST fallback: `tls.Config{…}` when types info is incomplete.
        None => match ty.as_ref() {
            Expr::SelectorExpr(sel) => {
                sel.sel.name == "Config"
                    && matches!(
                        sel.x.as_ref(),
                        Expr::Ident(id) if imported_pkg_path(ctx.pass, id).as_deref() == Some("crypto/tls")
                    )
            }
            _ => false,
        },
    };
    if !is_tls_config {
        return;
    }
    let mut versions = G402Versions::default();
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        let Expr::Ident(key) = kv.key.as_ref() else {
            continue;
        };
        if let Some(found) = ctx.field(&key.name, kv.value.as_ref(), &mut versions) {
            pending.push(found);
            return;
        }
    }
    // `complit.Pos()` is its type's position (after any `&`).
    pending.extend(g402_check_version(
        &versions,
        ctx.safe_default,
        ty.pos().0 as u32,
        lit.rbrace.0 as u32 + 1,
    ));
}

/// The assignment arm of `Match`: any token (`=`, `:=`, `+=`), only `Lhs[0]`
/// and `Rhs[0]`.
fn check_g402_assign(
    ctx: &G402Ctx<'_, '_>,
    assign: &AssignStmt,
    enabled: &HashSet<&'static str>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !enabled.contains("G402") || assign.lhs.is_empty() || assign.rhs.is_empty() {
        return;
    }
    let Expr::SelectorExpr(sel) = &assign.lhs[0] else {
        return;
    };
    let Some(name) = type_name_of(ctx.pass, &sel.x) else {
        return;
    };
    if !is_tls_config_assign_type_name(&name) {
        return;
    }
    let mut versions = G402Versions::default();
    if let Some(found) = ctx.field(&sel.sel.name, &assign.rhs[0], &mut versions) {
        pending.push(found);
        return;
    }
    pending.extend(g402_check_version(
        &versions,
        ctx.safe_default,
        assign.lhs[0].pos().0 as u32,
        guff::commentmap::node_end(guff::walk::NodeRef::AssignStmt(assign)).0 as u32,
    ));
}

fn is_read_timeout_field(name: &str) -> bool {
    name == "ReadHeaderTimeout" || name == "ReadTimeout"
}

/// gosec v2.30.0 `disablesTimeout`: `Info.Types[expr].Value` is an Int
/// constant `<= 0`, which net/http treats as no timeout at all.
fn g112_disables_timeout(pass: &Pass<'_>, expr: &Expr) -> bool {
    const_value(pass, expr).is_some_and(|v| {
        v.kind() == guff_constant::Kind::Int && guff_constant::sign(v) <= 0
    })
}

/// gosec v2.30.0 `containsReadHeaderTimeout`.
fn composite_has_timeout_field(pass: &Pass<'_>, lit: &CompositeLit) -> bool {
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        let Expr::Ident(key) = kv.key.as_ref() else {
            continue;
        };
        if is_read_timeout_field(&key.name) && !g112_disables_timeout(pass, &kv.value) {
            return true;
        }
    }
    false
}

/// gosec v2.30.0 `slowlorisFileState`, built once per file (`ctx.Root`).
/// Literals are keyed by their `{`, unique within a file.
#[derive(Default)]
struct G112FileState {
    /// `boundLits`: the variable or struct field a literal is assigned to.
    bound_lits: HashMap<u32, ObjectId>,
    /// `timeoutAssigns`: positions of `X.ReadHeaderTimeout = …` /
    /// `X.ReadTimeout = …` for each http.Server variable or field.
    timeout_assigns: HashMap<ObjectId, Vec<u32>>,
}

/// gosec v2.30.0 `serverLiteral`: through parentheses and a leading `&`.
fn g112_server_literal(expr: &Expr) -> Option<&CompositeLit> {
    let mut e = code::unparen(expr);
    if let Expr::UnaryExpr(u) = e {
        if u.op == Token::AND {
            e = code::unparen(&u.x);
        }
    }
    match e {
        Expr::CompositeLit(lit) => Some(lit),
        _ => None,
    }
}

/// gosec v2.30.0 `serverObject`: `ObjectOf(ident)` or `ObjectOf(sel.Sel)`,
/// so both `srv` and `a.srv` (the field object, shared by every `a`) are
/// tracked.
fn g112_server_object(pass: &Pass<'_>, expr: &Expr) -> Option<ObjectId> {
    match code::unparen(expr) {
        Expr::Ident(id) => object_of(pass, id),
        Expr::SelectorExpr(sel) => object_of(pass, &sel.sel),
        _ => None,
    }
}

/// gosec v2.30.0 `isHTTPServerType`: `obj.Type()`, one pointer level taken
/// off through the underlying type, is exactly `net/http.Server`.
fn g112_is_http_server_obj(pass: &Pass<'_>, obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(mut typ) = obj.typ(&artifacts.objects) else {
        return false;
    };
    if let TypeData::Pointer(p) = artifacts.types.get(typ.underlying(&artifacts.types)) {
        typ = p.elem();
    }
    type_string(&artifacts.types, &artifacts.objects, &artifacts.packages, typ, None)
        == "net/http.Server"
}

/// gosec v2.30.0 `newSlowlorisFileState`.
fn g112_file_state(pass: &Pass<'_>, file: &File) -> G112FileState {
    let mut state = G112FileState::default();
    let bind = |state: &mut G112FileState, lhs: &Expr, rhs: &Expr| {
        let Some(lit) = g112_server_literal(rhs) else {
            return;
        };
        if let Some(obj) = g112_server_object(pass, lhs) {
            state.bound_lits.insert(lit.lbrace.0 as u32, obj);
        }
    };
    preorder(NodeRef::File(file), |n| {
        match n {
            NodeRef::AssignStmt(assign) => {
                let same_len = assign.lhs.len() == assign.rhs.len();
                if same_len {
                    for (lhs, rhs) in assign.lhs.iter().zip(&assign.rhs) {
                        bind(&mut state, lhs, rhs);
                    }
                }
                for (i, lhs) in assign.lhs.iter().enumerate() {
                    let Expr::SelectorExpr(sel) = code::unparen(lhs) else {
                        continue;
                    };
                    if !is_read_timeout_field(&sel.sel.name) {
                        continue;
                    }
                    if same_len && g112_disables_timeout(pass, &assign.rhs[i]) {
                        continue;
                    }
                    let Some(obj) = g112_server_object(pass, &sel.x) else {
                        continue;
                    };
                    if !g112_is_http_server_obj(pass, obj) {
                        continue;
                    }
                    state.timeout_assigns.entry(obj).or_default().push(assign_pos(assign));
                }
            }
            NodeRef::ValueSpec(spec) => {
                if spec.names.len() == spec.values.len() {
                    for (name, value) in spec.names.iter().zip(&spec.values) {
                        if let Some(lit) = g112_server_literal(value) {
                            if let Some(obj) = object_of(pass, name) {
                                state.bound_lits.insert(lit.lbrace.0 as u32, obj);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        true
    });
    state
}

fn is_http_cookie_type_name(name: &str) -> bool {
    let bare = name.strip_prefix('*').unwrap_or(name);
    bare == "net/http.Cookie"
}

const G124_WHAT: &str =
    "http.Cookie missing or has insecure Secure, HttpOnly, or SameSite attribute";

/// Whether `expr` is `http.SameSiteLaxMode` or `http.SameSiteStrictMode`.
fn is_safe_samesite(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Expr::SelectorExpr(sel) = expr else {
        return false;
    };
    if sel.sel.name != "SameSiteLaxMode" && sel.sel.name != "SameSiteStrictMode" {
        return false;
    }
    matches!(
        sel.x.as_ref(),
        Expr::Ident(id) if imported_pkg_path(pass, id).as_deref() == Some("net/http")
    )
}

fn is_http_cookie_type_expr(pass: &Pass<'_>, ty: &Expr) -> bool {
    if let Some(name) = type_name_of(pass, ty) {
        return is_http_cookie_type_name(&name);
    }
    match ty {
        Expr::SelectorExpr(sel) => {
            sel.sel.name == "Cookie"
                && matches!(
                    sel.x.as_ref(),
                    Expr::Ident(id) if imported_pkg_path(pass, id).as_deref() == Some("net/http")
                )
        }
        Expr::StarExpr(star) => is_http_cookie_type_expr(pass, &star.x),
        _ => false,
    }
}

#[derive(Default)]
struct CookieSecurity {
    secure_ok: bool,
    http_only_ok: bool,
    same_site_ok: bool,
}

impl CookieSecurity {
    fn is_secure(&self) -> bool {
        self.secure_ok && self.http_only_ok && self.same_site_ok
    }

    fn record_field(&mut self, pass: &Pass<'_>, field: &str, value: &Expr) {
        match field {
            // gosec v2.30.0 `trackCookieFieldStore`: a value that
            // `cookieBoolValue` cannot resolve marks the field as set but
            // leaves the last known verdict in place, so `Secure: true`
            // followed by `c.Secure = x` stays secure.
            "Secure" => {
                if let Some(b) = g124_bool_value(pass, value, 0) {
                    self.secure_ok = b;
                }
            }
            "HttpOnly" => {
                if let Some(b) = g124_bool_value(pass, value, 0) {
                    self.http_only_ok = b;
                }
            }
            "SameSite" => {
                // SSA G124 only upgrades to safe (Lax/Strict); an unsafe value
                // does not clear a prior safe SameSite (gosec insecure_cookie).
                if is_safe_samesite(pass, value) {
                    self.same_site_ok = true;
                }
            }
            _ => {}
        }
    }
}

fn cookie_security_from_composite(pass: &Pass<'_>, lit: &CompositeLit) -> CookieSecurity {
    let mut sec = CookieSecurity::default();
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        let Expr::Ident(key) = kv.key.as_ref() else {
            continue;
        };
        sec.record_field(pass, &key.name, &kv.value);
    }
    sec
}

/// The type the checker recorded for a composite literal node.
///
/// Unlike [`type_name_of`] this takes the literal itself, so it also answers
/// for one that **elides** its type — `{…}` as an element of an array / slice
/// / map literal, where `lit.ty` is `None` and the only record of the type is
/// the checker's.
fn composite_lit_type_name(pass: &Pass<'_>, lit: &CompositeLit) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let tav = info.types.get(&lit.id)?;
    Some(type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        tav.typ,
        None,
    ))
}

/// Whether upstream's SSA G124 has an allocation to name for this literal.
///
/// gosec keys a cookie by the SSA value its field stores are rooted at and
/// drops any root whose `Pos()` is `token.NoPos`. Which literals survive that
/// is not "the ones that spell out their type":
///
/// | literal | root | reported |
/// |---|---|---|
/// | `&http.Cookie{…}` / `http.Cookie{…}` | `Alloc (complit)` at the `{` | yes |
/// | `[]*http.Cookie{{…}}`, `[1]*http.Cookie{{…}}`, `map[K]*http.Cookie{k: {…}}` | `Alloc (complit)` at the inner `{` | yes |
/// | `map[K]http.Cookie{k: {…}}`, `[]http.Cookie{{…}}`, `[1]http.Cookie{{…}}` | `Alloc (complit)` at the inner `{` | yes, since 2.14.0 |
///
/// The last row is x/tools v0.50 (golangci-lint 2.14.0). v0.44's `assign`
/// initialised a composite literal *in place* when the destination was an
/// address, and an element of a slice or array literal is one: the fields were
/// stored through an `IndexAddr` into the slicelit, which has no position, so
/// only a map — whose element has to be a value for `MapUpdate` — got an
/// allocation. v0.50 deleted that path; every element literal is built into its
/// own `Alloc` and copied, so an elided value is reported wherever it sits
/// (`cases/gosec`, `g124_elided.go`).
fn g124_lit_allocates_cookie(pass: &Pass<'_>, lit: &CompositeLit) -> bool {
    match lit.ty.as_deref() {
        Some(ty) => is_http_cookie_type_expr(pass, ty),
        None => matches!(
            composite_lit_type_name(pass, lit).as_deref(),
            Some("*net/http.Cookie" | "net/http.Cookie")
        ),
    }
}

fn check_g124_composite(
    pass: &Pass<'_>,
    lit: &CompositeLit,
    enabled: &HashSet<&'static str>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !enabled.contains("G124") {
        return;
    }
    if !g124_lit_allocates_cookie(pass, lit) {
        return;
    }
    report_g124_lit(pass, lit, pending);
}

/// Report `lit` unless its Secure / HttpOnly / SameSite fields are all safe.
///
/// gosec v2.30.0 keys a `cookieState` by the SSA value a field store's
/// `FieldAddr` is rooted at (`cookieRoot` stops at the first
/// `*http.Cookie`-typed value). The literal's own keyed fields are stores on
/// its `Alloc (complit)`; a later `c.F = v` joins that state only when `c`
/// is a lifted local whose definition reaching the store is this very
/// `&http.Cookie{…}` (no `Phi`). Everything else roots elsewhere and does
/// not touch the literal's verdict:
///
/// - a store inside a closure, or on a variable whose address is taken
///   (`&c`, captured by a `func` literal): the variable stays in memory and
///   every use is a fresh `UnOp` load;
/// - a store after a merge (`if … { c = &http.Cookie{} }`): a `Phi`;
/// - a value-typed binding (`c := http.Cookie{…}`): the literal is built in
///   its own `Alloc` and copied into `c`'s;
/// - a sibling-scope variable of the same name: another object.
///
/// Those other roots are reported at their own positions by
/// [`check_g124_store_roots`].
///
/// A literal with no fields stores nothing through a `FieldAddr` (go/ssa
/// zeroes the whole struct), so upstream has no state for it unless a later
/// store joins.
fn report_g124_lit(
    pass: &Pass<'_>,
    lit: &CompositeLit,
    pending: &mut Vec<(u32, u32, String)>,
) {
    let mut sec = cookie_security_from_composite(pass, lit);
    let joined = g124_fold_lit_stores(pass, lit, &mut sec);
    if lit.elts.is_empty() && !joined {
        return;
    }
    if sec.is_secure() {
        return;
    }
    pending.push((lit.lbrace.0 as u32, lit.rbrace.0 as u32, format!("G124: {G124_WHAT}")));
}

/// Fold the field stores that land on `lit`'s allocation into `sec` (see
/// [`report_g124_lit`]). Returns whether any did.
fn g124_fold_lit_stores(pass: &Pass<'_>, lit: &CompositeLit, sec: &mut CookieSecurity) -> bool {
    let lit_pos = lit.lbrace.0 as u32;
    let Some(func) = g124_innermost_func(pass, lit_pos) else {
        return false;
    };
    if g124_cookie_lit_binding(pass, func.body, lit_pos).is_none() {
        return false;
    }
    let mut joined = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(func.body), |n| {
        match n {
            // A store in a closure (or a range-over-func body) goes through a
            // free variable's load; the literal cannot sit in a function
            // nested below its innermost one.
            NodeRef::FuncLit(_) => return false,
            NodeRef::RangeStmt(st) if g124_is_range_func(pass, st) => return false,
            n => g124_for_each_field_store(n, |sel, rhs| {
                let base = g124_store_base(&sel.x);
                if g124_value_is_lit(pass, &func, base, base.pos().0 as u32, lit_pos, 0) {
                    joined = true;
                    if let Some(rhs) = rhs {
                        sec.record_field(pass, &sel.sel.name, rhs);
                    }
                }
            }),
        }
        true
    });
    joined
}

/// Whether `expr`, evaluated at `at` in `func`, is the SSA value of the
/// `&http.Cookie{…}` at `lit_pos`: the literal itself, or a lifted local
/// whose single reaching definition is (a copy of) it. go/ssa's `lift`
/// renames `d := c` to the same value, so a store through `d` lands on the
/// literal's allocation too.
fn g124_value_is_lit(
    pass: &Pass<'_>,
    func: &G124Func<'_>,
    expr: &Expr,
    at: u32,
    lit_pos: u32,
    depth: usize,
) -> bool {
    if depth > G124_MAX_DEPTH {
        return false;
    }
    if g124_is_addr_of_lit(expr, lit_pos) {
        return true;
    }
    let Expr::Ident(id) = strip_parens(expr) else {
        return false;
    };
    let Some(obj) = object_of(pass, id) else {
        return false;
    };
    // `c.F = v` on a `*http.Cookie` local does not take `c`'s address, so
    // selectors do not keep it in memory here.
    if g124_var_kind_with(pass, func, obj, false).is_none() {
        return false;
    }
    let w = G124Writes { pass, obj };
    match w.in_list(&func.body.list, at) {
        G124Search::Found(G124Def::Value(def)) => {
            g124_value_is_lit(pass, func, def, def.pos().0 as u32, lit_pos, depth + 1)
        }
        _ => false,
    }
}

/// The variable `lit` is bound to by `c := &http.Cookie{…}`,
/// `c = &http.Cookie{…}` or `var c = &http.Cookie{…}` directly in `body`
/// (not inside a nested function literal).
fn g124_cookie_lit_binding(
    pass: &Pass<'_>,
    body: &guff::ast::BlockStmt,
    lit_pos: u32,
) -> Option<ObjectId> {
    let mut found = None;
    guff::walk::preorder_prune(NodeRef::BlockStmt(body), |n| {
        if found.is_some() {
            return false;
        }
        match n {
            NodeRef::FuncLit(_) => return false,
            NodeRef::RangeStmt(st) if g124_is_range_func(pass, st) => return false,
            NodeRef::AssignStmt(assign)
                if matches!(assign.tok, Some(Token::ASSIGN | Token::DEFINE))
                    && assign.lhs.len() == assign.rhs.len() =>
            {
                for (lhs, rhs) in assign.lhs.iter().zip(assign.rhs.iter()) {
                    if g124_is_addr_of_lit(rhs, lit_pos) {
                        if let Expr::Ident(id) = strip_parens(lhs) {
                            found = object_of(pass, id);
                        }
                    }
                }
            }
            NodeRef::ValueSpec(spec) if spec.names.len() == spec.values.len() => {
                for (name, val) in spec.names.iter().zip(spec.values.iter()) {
                    if g124_is_addr_of_lit(val, lit_pos) {
                        found = object_of(pass, name);
                    }
                }
            }
            _ => {}
        }
        true
    });
    found
}

/// `&http.Cookie{…}` (possibly parenthesized) whose `{` is at `lit_pos`.
fn g124_is_addr_of_lit(expr: &Expr, lit_pos: u32) -> bool {
    match strip_parens(expr) {
        Expr::UnaryExpr(u) if u.op == Token::AND => {
            matches!(strip_parens(&u.x), Expr::CompositeLit(cl) if cl.lbrace.0 as u32 == lit_pos)
        }
        _ => false,
    }
}

/// gosec v2.30.0 `cookieRoot` for the cookies that are *not* a
/// `&http.Cookie{…}` literal (those fold their later stores in
/// [`report_g124_lit`]).
///
/// Upstream keys a `cookieState` by the SSA value a field store's `FieldAddr`
/// goes through and reports it at that value's `Pos()` (dropping
/// `token.NoPos`). Measured on golangci-lint 2.16.0, the value and its
/// position are:
///
/// | store base | SSA value | reported at |
/// |---|---|---|
/// | lifted `*http.Cookie` local after a merge | `Phi` | the variable's declaration |
/// | lifted `*http.Cookie` parameter | `Parameter` | the parameter's name |
/// | variable kept in memory (`&c`, captured, global, deferred named result) | `UnOp` load, **one per use** | the identifier at the store |
/// | `f()`, `new(T)`, `x.(*http.Cookie)` | `Call` / `Alloc` / `TypeAssert` | the `(` |
/// | `*pp` | `UnOp` load | the `*` |
/// | `h.c`, `pkg.G` | load / `Field` | the selector |
/// | `cs[i]`, `m[k]` | load / `Lookup` | the `[` |
/// | `<-ch` | `UnOp` recv | the `<-` |
/// | value-typed variable, parameter or global (`var c http.Cookie`) | `Alloc` / `FreeVar` / `Global` | its declaration |
/// | value-typed field / element (`h.cv`, `arr[i]`) | `FieldAddr` / `IndexAddr` | the selector / the `[` |
///
/// A definition with no position — the zero value, a tuple element
/// (`c, err := f()`), a range value — creates no report. Each closure sees a
/// captured variable through its own `FreeVar`, so states are kept per
/// innermost function; a package-level value variable is one `Global` for
/// the whole package.
fn check_g124_store_roots(
    pass: &Pass<'_>,
    enabled: &HashSet<&'static str>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !enabled.contains("G124") {
        return;
    }
    // Insertion order keeps the output deterministic.
    let mut states: Vec<(G124Key, u32, u32, CookieSecurity)> = Vec::new();
    for file in pass.files() {
        preorder(NodeRef::File(file), |n| {
            g124_for_each_field_store(n, |sel, rhs| {
                let root = match type_name_of(pass, &sel.x).as_deref() {
                    Some("*net/http.Cookie") | Some("net/http.Cookie") => {
                        let Some(func) = g124_innermost_func(pass, sel.sel.name_pos.0 as u32) else {
                            return;
                        };
                        let ptr = type_name_of(pass, &sel.x).as_deref() == Some("*net/http.Cookie");
                        if ptr {
                            g124_ptr_root(pass, &func, &sel.x, sel.sel.name_pos.0 as u32, 0)
                        } else {
                            g124_addr_root(pass, &func, &sel.x, sel.sel.name_pos.0 as u32)
                        }
                    }
                    _ => return,
                };
                let Some(G124Root::Value { key, start, end }) = root else {
                    return;
                };
                let i = match states.iter().position(|s| s.0 == key) {
                    Some(i) => i,
                    None => {
                        states.push((key, start, end, CookieSecurity::default()));
                        states.len() - 1
                    }
                };
                if let Some(rhs) = rhs {
                    states[i].3.record_field(pass, &sel.sel.name, rhs);
                }
            });
            true
        });
    }
    let mut seen = HashSet::new();
    for (_, start, end, sec) in states {
        if !sec.is_secure() && seen.insert(start) {
            pending.push((start, end, format!("G124: {G124_WHAT}")));
        }
    }
}

/// Identity of an SSA value a cookie store is rooted at (see
/// [`check_g124_store_roots`]).
#[derive(PartialEq)]
enum G124Key {
    /// A value made by one instruction: a load, call, lookup, …
    At(u32),
    /// The `Parameter`, `Alloc` or `FreeVar` of a variable in the function
    /// whose body opens at the first field.
    Var(u32, ObjectId),
    /// A lifted variable's `Phi`. go/ssa places one per merge point; guff
    /// does not tell them apart.
    Phi(u32, ObjectId),
    /// A package-level variable's `Global`.
    Global(ObjectId),
}

enum G124Root {
    /// `&http.Cookie{…}`: reported by [`report_g124_lit`].
    Lit,
    Value { key: G124Key, start: u32, end: u32 },
}

fn g124_at(start: u32, end: u32) -> Option<G124Root> {
    Some(G124Root::Value { key: G124Key::At(start), start, end })
}

/// The declaration of a variable, as a `(start, end)` report span.
fn g124_decl_span(pass: &Pass<'_>, obj: ObjectId) -> Option<(u32, u32)> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let pos = obj.pos(&artifacts.objects);
    (pos != 0).then(|| (pos, pos + obj.name(&artifacts.objects).len() as u32))
}

/// Where a variable referenced from `func` lives.
enum G124VarHome {
    /// Package level.
    Global,
    /// Declared in `func` itself (a parameter, result or local).
    Local,
    /// Declared in an enclosing function: a `FreeVar`.
    Captured,
}

fn g124_var_home(pass: &Pass<'_>, func: &G124Func<'_>, obj: ObjectId) -> Option<G124VarHome> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return None;
    }
    let pkg = obj.pkg(&artifacts.objects)?;
    if obj.parent(&artifacts.objects) == Some(artifacts.packages.get(pkg).scope()) {
        return Some(G124VarHome::Global);
    }
    let pos = obj.pos(&artifacts.objects);
    if func.start() <= pos && pos <= func.body.rbrace.0 as u32 {
        Some(G124VarHome::Local)
    } else {
        Some(G124VarHome::Captured)
    }
}

/// Whether an identifier in `func` (its signature or body) declares `obj`.
fn g124_has_def(pass: &Pass<'_>, func: &G124Func<'_>, obj: ObjectId) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let mut found = false;
    let roots = func
        .ty
        .map(NodeRef::FuncType)
        .into_iter()
        .chain(func.range_vars().map(|e| guff::walk::expr_ref(e)))
        .chain([NodeRef::BlockStmt(func.body)]);
    for root in roots {
        preorder(root, |n| {
            if let NodeRef::Ident(id) = n {
                if info.defs.get(&id.id).copied().flatten() == Some(obj) {
                    found = true;
                }
            }
            !found
        });
    }
    found
}

/// Whether a closure in `func` refers to `obj` or `&obj` is taken: `lift`
/// keeps it in memory.
fn g124_escapes(pass: &Pass<'_>, func: &G124Func<'_>, obj: ObjectId) -> bool {
    let is_obj = |e: &Expr| matches!(strip_parens(e), Expr::Ident(id) if object_of(pass, id) == Some(obj));
    let mut found = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(func.body), |n| {
        match n {
            NodeRef::FuncLit(lit) => {
                preorder(NodeRef::FuncLit(lit), |m| {
                    if let NodeRef::Ident(id) = m {
                        found |= object_of(pass, id) == Some(obj);
                    }
                    !found
                });
                return false;
            }
            NodeRef::UnaryExpr(u) if u.op == Token::AND && is_obj(&u.x) => found = true,
            NodeRef::RangeStmt(st) if g124_range_func_captures(pass, st, obj) => found = true,
            _ => {}
        }
        !found
    });
    found
}

/// Whether `st` ranges over a function (`for … range seq` with an
/// `iter.Seq`): go/ssa builds its body as a synthesized yield function.
fn g124_is_range_func(pass: &Pass<'_>, st: &guff::ast::RangeStmt) -> bool {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let ta = &artifacts.types;
    let Some(typ) = info.types.get(&st.x.id()).map(|tav| tav.typ) else {
        return false;
    };
    // go/ssa switches on `typeparams.CoreType`: a type parameter ranges over
    // a function when every term of its constraint's type set does.
    let u = typ.underlying(ta).underlying(ta);
    let core = if matches!(ta.get(typ), TypeData::TypeParam(_)) {
        let TypeData::Interface(i) = ta.get(u) else {
            return false;
        };
        let Some(terms) = i.cached_typeset().and_then(|ts| ts.term_types()) else {
            return false;
        };
        let mut core = None;
        for term in terms {
            let tu = term.underlying(ta);
            match core {
                None => core = Some(tu),
                Some(c) if c == tu => {}
                Some(_) => return false,
            }
        }
        match core {
            Some(c) => c,
            None => return false,
        }
    } else {
        u
    };
    matches!(ta.get(core), TypeData::Signature(_))
}

/// Whether the body of the range-over-func `st` returns values (outside
/// nested function literals). go/ssa's yield function stores a `return`'s
/// operands through the enclosing function's result variables, so every
/// named result becomes one of its free variables. A bare `return` stores
/// nothing and captures none.
fn g124_range_func_returns(st: &guff::ast::RangeStmt) -> bool {
    let mut found = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(&st.body), |n| {
        match n {
            NodeRef::FuncLit(_) => return false,
            NodeRef::ReturnStmt(r) if !r.results.is_empty() => found = true,
            _ => {}
        }
        !found
    });
    found
}

/// Whether the yield function go/ssa synthesizes for a range-over-func
/// `st` refers to `obj` of the enclosing function: from its body, or as a
/// key / value it assigns (`for c = range seq`). Such a variable is a free
/// variable of the yield function, so the enclosing function keeps it in
/// memory.
fn g124_range_func_captures(pass: &Pass<'_>, st: &guff::ast::RangeStmt, obj: ObjectId) -> bool {
    if !g124_is_range_func(pass, st) {
        return false;
    }
    let assigned = (st.tok == Some(Token::ASSIGN))
        .then(|| st.key.iter().chain(st.value.iter()))
        .into_iter()
        .flatten()
        .map(|e| guff::walk::expr_ref(e));
    let mut found = false;
    for root in assigned.chain([NodeRef::BlockStmt(&st.body)]) {
        preorder(root, |n| {
            if let NodeRef::Ident(id) = n {
                found |= object_of(pass, id) == Some(obj);
            }
            !found
        });
    }
    found
}

/// Whether `func` (not its closures) has a `break`, `continue` or `select`.
fn g124_has_jumps(func: &G124Func<'_>) -> bool {
    let mut found = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(func.body), |n| {
        match n {
            NodeRef::FuncLit(_) => return false,
            NodeRef::BranchStmt(b) if matches!(b.tok, Token::BREAK | Token::CONTINUE) => {
                found = true;
            }
            NodeRef::SelectStmt(_) => found = true,
            _ => {}
        }
        !found
    });
    found
}

/// Whether the receive at `op_pos` is the comm of a `select` that go/ssa
/// does not lower to a plain receive (more than one clause, or a `default`).
fn g124_recv_in_select(func: &G124Func<'_>, op_pos: u32) -> bool {
    let mut found = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(func.body), |n| {
        if let NodeRef::SelectStmt(sel) = n {
            let in_comm = sel.body.list.iter().any(|c| match c {
                guff::ast::Stmt::CommClause(cc) => cc
                    .comm
                    .as_deref()
                    .is_some_and(|comm| g124_stmt_contains(comm, op_pos)),
                _ => false,
            });
            if in_comm {
                let lone = sel.body.list.len() == 1
                    && matches!(&sel.body.list[0], guff::ast::Stmt::CommClause(cc) if cc.comm.is_some());
                found = !lone;
                return false;
            }
        }
        true
    });
    found
}

fn g124_has_goto(func: &G124Func<'_>) -> bool {
    let mut found = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(func.body), |n| {
        match n {
            NodeRef::FuncLit(_) => return false,
            NodeRef::BranchStmt(b) if matches!(b.tok, Token::GOTO | Token::FALLTHROUGH) => {
                found = true;
            }
            _ => {}
        }
        !found
    });
    found
}

/// The SSA value a `*http.Cookie` expression `e`, evaluated at `at` in
/// `func`, is (`cookieRoot` stops at the first `*http.Cookie`-typed value).
fn g124_ptr_root(
    pass: &Pass<'_>,
    func: &G124Func<'_>,
    e: &Expr,
    at: u32,
    depth: usize,
) -> Option<G124Root> {
    if depth > G124_MAX_DEPTH {
        return None;
    }
    match strip_parens(e) {
        Expr::UnaryExpr(u) if u.op == Token::AND => match strip_parens(&u.x) {
            Expr::CompositeLit(_) => Some(G124Root::Lit),
            x => g124_addr_root(pass, func, x, at),
        },
        // go/ssa lowers only a `select` with one case and no `default` to a
        // plain receive; any other `select` yields a `Select` and an
        // `Extract`, neither of which has a position.
        Expr::UnaryExpr(u) if u.op == Token::ARROW => {
            if g124_recv_in_select(func, u.op_pos.0 as u32) {
                return None;
            }
            g124_at(u.op_pos.0 as u32, u.op_pos.0 as u32 + 2)
        }
        Expr::Ident(id) => {
            let obj = object_of(pass, id)?;
            let load = || g124_at(id.name_pos.0 as u32, id.end().0 as u32);
            match g124_var_home(pass, func, obj)? {
                G124VarHome::Global | G124VarHome::Captured => return load(),
                G124VarHome::Local => {}
            }
            // `c.F = v` dereferences a pointer local; it does not take its
            // address.
            let kind = match g124_var_kind_with(pass, func, obj, false) {
                Some(kind) => kind,
                // A type switch's clause variable has no defining identifier.
                // go/ssa binds it to a comma-ok `Extract` (no position) unless
                // the clause reassigns it.
                None if !g124_has_def(pass, func, obj) && !g124_escapes(pass, func, obj) => {
                    G124VarKind::Local
                }
                // Kept in memory (`&c`, captured, a deferring function's
                // named result): every use is a fresh load. `goto` is only
                // outside what the structured search below can follow.
                None => return if g124_has_goto(func) { None } else { load() },
            };
            let w = G124Writes { pass, obj };
            match w.in_list(&func.body.list, at) {
                G124Search::Found(G124Def::Value(def)) => {
                    g124_ptr_root(pass, func, def, def.pos().0 as u32, depth + 1)
                }
                // The zero value (`nil`) and a tuple element have no position.
                G124Search::Found(G124Def::Zero | G124Def::Opaque) => None,
                // `lift` gives the `Phi` the `Alloc`'s position, which go/ssa
                // takes from the declaration (the parameter for a parameter:
                // every parameter is spilled first).
                // `G124Writes` follows structured merges only: a branch that
                // leaves by `break` / `continue`, and a one-case `select`
                // (straight-line code in go/ssa), read as merges there.
                // Rather than report a `Phi` that is not one, report nothing.
                G124Search::Unknown if g124_has_jumps(func) => None,
                G124Search::Unknown => {
                    let (start, end) = g124_decl_span(pass, obj)?;
                    let key = G124Key::Phi(func.body.lbrace.0 as u32, obj);
                    Some(G124Root::Value { key, start, end })
                }
                G124Search::NotFound if kind == G124VarKind::Param => {
                    let (start, end) = g124_decl_span(pass, obj)?;
                    let key = G124Key::Var(func.body.lbrace.0 as u32, obj);
                    Some(G124Root::Value { key, start, end })
                }
                G124Search::NotFound => None,
            }
        }
        Expr::CallExpr(call) => {
            let info = pass.types_info()?;
            let is_conv = info
                .types
                .get(&call.fun.id())
                .is_some_and(|t| t.mode == guff_types::operand::OperandMode::TypeExpr);
            // go/ssa `emitConv` returns the operand of an identity
            // conversion itself.
            if is_conv
                && call.args.len() == 1
                && type_name_of(pass, &call.args[0]).as_deref() == Some("*net/http.Cookie")
            {
                return g124_ptr_root(pass, func, &call.args[0], at, depth + 1);
            }
            g124_at(call.lparen.0 as u32, call.lparen.0 as u32 + 1)
        }
        Expr::StarExpr(star) => g124_at(star.star.0 as u32, star.star.0 as u32 + 1),
        Expr::SelectorExpr(sel) => g124_at(sel.sel.name_pos.0 as u32, sel.sel.end().0 as u32),
        Expr::IndexExpr(ix) => g124_at(ix.lbrack.0 as u32, ix.lbrack.0 as u32 + 1),
        Expr::TypeAssertExpr(ta) if ta.ty.is_some() => {
            g124_at(ta.lparen.0 as u32, ta.lparen.0 as u32 + 1)
        }
        _ => None,
    }
}

/// The SSA address of an addressable `http.Cookie` value `x` in `func` (the
/// `FieldAddr` of `x.F` goes through it).
fn g124_addr_root(pass: &Pass<'_>, func: &G124Func<'_>, x: &Expr, at: u32) -> Option<G124Root> {
    match strip_parens(x) {
        Expr::Ident(id) => {
            let obj = object_of(pass, id)?;
            let key = match g124_var_home(pass, func, obj)? {
                G124VarHome::Global => G124Key::Global(obj),
                G124VarHome::Local | G124VarHome::Captured => {
                    G124Key::Var(func.body.lbrace.0 as u32, obj)
                }
            };
            let (start, end) = g124_decl_span(pass, obj)?;
            Some(G124Root::Value { key, start, end })
        }
        Expr::StarExpr(star) => g124_ptr_root(pass, func, &star.x, at, 0),
        // A qualified identifier names another package's global, whose
        // declaration is not in this package.
        Expr::SelectorExpr(sel)
            if matches!(strip_parens(&sel.x), Expr::Ident(id) if imported_pkg_path(pass, id).is_some()) =>
        {
            None
        }
        Expr::SelectorExpr(sel) => g124_at(sel.sel.name_pos.0 as u32, sel.sel.end().0 as u32),
        Expr::IndexExpr(ix) => g124_at(ix.lbrack.0 as u32, ix.lbrack.0 as u32 + 1),
        _ => None,
    }
}

/// Call `f` for every field store `x.F` the node performs, with the stored
/// expression when there is one: `x.F = v` (and `op=`), the parts of a tuple
/// assignment or a range clause (no single value), and `x.F++` / `x.F--`.
/// Each is a go/ssa `Store` through a `FieldAddr`.
fn g124_for_each_field_store<'n>(
    n: NodeRef<'n>,
    mut f: impl FnMut(&'n guff::ast::SelectorExpr, Option<&'n Expr>),
) {
    let mut lhs = |e: &'n Expr, rhs: Option<&'n Expr>| {
        if let Expr::SelectorExpr(sel) = strip_parens(e) {
            f(sel, rhs);
        }
    };
    match n {
        NodeRef::AssignStmt(assign) => {
            let paired = assign.lhs.len() == assign.rhs.len();
            for (i, l) in assign.lhs.iter().enumerate() {
                lhs(l, if paired { Some(&assign.rhs[i]) } else { None });
            }
        }
        NodeRef::IncDecStmt(st) => lhs(&st.x, None),
        NodeRef::RangeStmt(st) if st.tok == Some(Token::ASSIGN) => {
            if let Some(k) = &st.key {
                lhs(k, None);
            }
            if let Some(v) = &st.value {
                lhs(v, None);
            }
        }
        _ => {}
    }
}

/// The pointer a field store goes through: `c` in `c.F` and `(*c).F`.
fn g124_store_base(x: &Expr) -> &Expr {
    match strip_parens(x) {
        Expr::StarExpr(star) => strip_parens(&star.x),
        e => e,
    }
}

/// gosec `MaxDepth`: bound on the `!` chain and on local-to-local copies.
const G124_MAX_DEPTH: usize = 20;

/// gosec v2.30.0 `cookieBoolValue` over the value a `Secure` / `HttpOnly`
/// store holds once go/ssa has lifted the function's locals.
///
/// Upstream sees a `*ssa.Const` (go/types folded the expression — `true`,
/// a named constant, `!F`, `bool(true)`), or an `UnOp NOT` chain ending in
/// one. A local whose reaching definition is constant lifts to that `Const`,
/// so `t := true; c.Secure = t` and `f := false; c.Secure = !f` resolve; a
/// `Phi`, `Parameter`, global `Load`, conversion or call does not.
fn g124_bool_value(pass: &Pass<'_>, expr: &Expr, depth: usize) -> Option<bool> {
    if depth > G124_MAX_DEPTH {
        return None;
    }
    if let Some(val) = const_value(pass, expr) {
        return (val.kind() == guff_constant::Kind::Bool).then(|| guff_constant::bool_val(val));
    }
    match expr {
        Expr::ParenExpr(p) => g124_bool_value(pass, &p.x, depth + 1),
        Expr::UnaryExpr(u) if u.op == Token::NOT => {
            g124_bool_value(pass, &u.x, depth + 1).map(|b| !b)
        }
        // go/ssa `emitConv` returns the operand itself when the types are
        // identical (`bool(t)` for a `bool` t); any other conversion is a
        // `ChangeType` / `Convert` that `cookieBoolValue` does not look through.
        Expr::CallExpr(call) if call.args.len() == 1 && !call.ellipsis.is_valid() => {
            let info = pass.types_info()?;
            let fun = info.types.get(&call.fun.id())?;
            if fun.mode != guff_types::operand::OperandMode::TypeExpr {
                return None;
            }
            let arg = info.types.get(&call.args[0].id())?;
            if arg.typ != fun.typ {
                return None;
            }
            g124_bool_value(pass, &call.args[0], depth + 1)
        }
        Expr::Ident(id) => {
            let obj = object_of(pass, id)?;
            let pos = id.name_pos.0 as u32;
            let func = g124_innermost_func(pass, pos)?;
            g124_local_reaching_bool(pass, &func, obj, pos, depth + 1)
        }
        _ => None,
    }
}

/// The innermost function whose body holds `pos`: a declaration, a literal,
/// or the yield function go/ssa synthesizes for the body of a range over a
/// function (`for … range seq`).
struct G124Func<'a> {
    /// `None` for a range-over-func body.
    ty: Option<&'a guff::ast::FuncType>,
    /// The range-over-func statement whose body this is.
    range: Option<&'a guff::ast::RangeStmt>,
    body: &'a guff::ast::BlockStmt,
}

impl<'a> G124Func<'a> {
    /// Where the variables this function declares can start: its signature,
    /// or the `for` of a range-over-func (`for c := range seq`).
    fn start(&self) -> u32 {
        match (self.ty, self.range) {
            (Some(ty), _) => ty.pos().0 as u32,
            (None, Some(st)) => st.for_.0 as u32,
            (None, None) => self.body.lbrace.0 as u32,
        }
    }

    /// The key and value a range-over-func declares (`for k, v := range seq`):
    /// locals of the yield function, stored from its parameters.
    fn range_vars(&self) -> impl Iterator<Item = &'a Expr> {
        self.range
            .filter(|st| st.tok == Some(Token::DEFINE))
            .into_iter()
            .flat_map(|st| st.key.iter().chain(st.value.iter()))
    }
}

fn g124_innermost_func<'a>(pass: &'a Pass<'_>, pos: u32) -> Option<G124Func<'a>> {
    let within = |b: &guff::ast::BlockStmt| b.lbrace.0 as u32 <= pos && pos <= b.rbrace.0 as u32;
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::FuncDecl(func) = decl else {
                continue;
            };
            let Some(body) = func.body.as_ref() else {
                continue;
            };
            if !within(body) {
                continue;
            }
            let mut found = G124Func { ty: Some(&func.ty), range: None, body };
            guff::walk::preorder_prune(NodeRef::BlockStmt(body), |n| {
                match n {
                    NodeRef::FuncLit(lit) => {
                        if !within(&lit.body) {
                            return false;
                        }
                        found = G124Func { ty: Some(&lit.ty), range: None, body: &lit.body };
                    }
                    NodeRef::RangeStmt(st) if within(&st.body) && g124_is_range_func(pass, st) => {
                        found = G124Func { ty: None, range: Some(st), body: &st.body };
                    }
                    _ => {}
                }
                true
            });
            return Some(found);
        }
    }
    None
}

enum G124Search<'a> {
    /// The definition that reaches the use on every path.
    Found(G124Def<'a>),
    /// Nothing before the use in this subtree writes the variable.
    NotFound,
    /// More than one definition can reach the use (an SSA `Phi`).
    Unknown,
}

enum G124Def<'a> {
    Value(&'a Expr),
    /// `var t bool`: go/ssa stores the zero value.
    Zero,
    /// A write whose value has no single expression (`t, err = f()`,
    /// `t = <-ch`, a range key).
    Opaque,
}

#[derive(PartialEq)]
enum G124VarKind {
    Param,
    NamedResult,
    Local,
}

/// Whether `obj` is a variable of `func` that go/ssa lifts to SSA registers,
/// and what it starts out as.
///
/// `lift` keeps an `Alloc` in memory when its address escapes: `&t`, a
/// closure that refers to it (a free variable), or a pointer-receiver method
/// call (approximated as any `t.x` selector). Named results stay in memory
/// when the function defers. `goto` and `fallthrough` are refused because
/// the reaching-definition walk below follows only structured control flow.
fn g124_var_kind(pass: &Pass<'_>, func: &G124Func<'_>, obj: ObjectId) -> Option<G124VarKind> {
    g124_var_kind_with(pass, func, obj, true)
}

/// [`g124_var_kind`], with the `t.x` selector rule optional: a pointer
/// variable's selectors dereference it rather than take its address.
fn g124_var_kind_with(
    pass: &Pass<'_>,
    func: &G124Func<'_>,
    obj: ObjectId,
    selector_escapes: bool,
) -> Option<G124VarKind> {
    let is_obj = |id: &Ident| object_of(pass, id) == Some(obj);
    let mut kind = None;
    if let Some(params) = func.ty.and_then(|ty| ty.params.as_ref()) {
        if params.list.iter().flat_map(|f| &f.names).any(|n| is_obj(n)) {
            kind = Some(G124VarKind::Param);
        }
    }
    if let Some(results) = func.ty.and_then(|ty| ty.results.as_ref()) {
        if results.list.iter().flat_map(|f| &f.names).any(|n| is_obj(n)) {
            kind = Some(G124VarKind::NamedResult);
        }
    }
    // A range-over-func key / value: its definition reaching the body's
    // start is the yield function's `Parameter`, whose position is not in
    // the range statement (it comes from the iterator's signature).
    if func.range_vars().any(|e| matches!(strip_parens(e), Expr::Ident(id) if is_obj(id))) {
        kind = Some(G124VarKind::Local);
    }
    let mut escapes = false;
    let mut has_defer = false;
    guff::walk::preorder_prune(NodeRef::BlockStmt(func.body), |n| {
        if escapes {
            return false;
        }
        match n {
            NodeRef::FuncLit(lit) => {
                preorder(NodeRef::FuncLit(lit), |m| {
                    if let NodeRef::Ident(id) = m {
                        if is_obj(id) {
                            escapes = true;
                            return false;
                        }
                    }
                    true
                });
                return false;
            }
            NodeRef::UnaryExpr(u) if u.op == Token::AND => {
                if matches!(strip_parens(&u.x), Expr::Ident(id) if is_obj(id)) {
                    escapes = true;
                }
            }
            NodeRef::RangeStmt(st)
                if g124_range_func_captures(pass, st, obj)
                    || (kind == Some(G124VarKind::NamedResult)
                        && g124_is_range_func(pass, st)
                        && g124_range_func_returns(st)) =>
            {
                escapes = true;
            }
            NodeRef::SelectorExpr(sel) if selector_escapes => {
                if matches!(strip_parens(&sel.x), Expr::Ident(id) if is_obj(id)) {
                    escapes = true;
                }
            }
            NodeRef::BranchStmt(b) if matches!(b.tok, Token::GOTO | Token::FALLTHROUGH) => {
                escapes = true;
            }
            NodeRef::DeferStmt(_) => has_defer = true,
            NodeRef::Ident(id) if kind.is_none() => {
                if pass
                    .types_info()
                    .and_then(|info| info.defs.get(&id.id).copied().flatten())
                    == Some(obj)
                {
                    kind = Some(G124VarKind::Local);
                }
            }
            _ => {}
        }
        true
    });
    if escapes || (has_defer && kind == Some(G124VarKind::NamedResult)) {
        return None;
    }
    kind
}

fn strip_parens(mut e: &Expr) -> &Expr {
    while let Expr::ParenExpr(p) = e {
        e = &p.x;
    }
    e
}

/// The constant the definition of `obj` reaching `use_pos` lifts to.
fn g124_local_reaching_bool(
    pass: &Pass<'_>,
    func: &G124Func<'_>,
    obj: ObjectId,
    use_pos: u32,
    depth: usize,
) -> Option<bool> {
    let kind = g124_var_kind(pass, func, obj)?;
    let w = G124Writes { pass, obj };
    match w.in_list(&func.body.list, use_pos) {
        G124Search::Found(G124Def::Value(e)) => g124_bool_value(pass, e, depth),
        G124Search::Found(G124Def::Zero) => Some(false),
        G124Search::Found(G124Def::Opaque) | G124Search::Unknown => None,
        // A parameter enters as its `*ssa.Parameter`; a named result is
        // zeroed at entry.
        G124Search::NotFound => (kind == G124VarKind::NamedResult).then_some(false),
    }
}

/// Structured reaching-definition search for one variable.
struct G124Writes<'p, 'a> {
    pass: &'p Pass<'a>,
    obj: ObjectId,
}

fn g124_contains(pos: u32, from: guff::Pos, to: guff::Pos) -> bool {
    from.0 as u32 <= pos && pos < to.0 as u32
}

fn g124_stmt_contains(s: &guff::ast::Stmt, pos: u32) -> bool {
    g124_contains(pos, s.pos(), s.end())
}

impl<'p, 'a> G124Writes<'p, 'a> {
    fn is_obj(&self, e: &Expr) -> bool {
        matches!(strip_parens(e), Expr::Ident(id) if object_of(self.pass, id) == Some(self.obj))
    }

    /// The use lies in `stmts`: search the statement holding it, then the
    /// statements before it, last first.
    fn in_list<'s>(&self, stmts: &'s [guff::ast::Stmt], pos: u32) -> G124Search<'s> {
        let Some(i) = stmts.iter().position(|s| g124_stmt_contains(s, pos)) else {
            return G124Search::Unknown;
        };
        match self.in_stmt(&stmts[i], pos) {
            G124Search::NotFound => self.scan_back(&stmts[..i]),
            r => r,
        }
    }

    /// Straight-line predecessors: the last direct write wins; a nested
    /// write (inside an `if`, a loop, a `switch`) means a `Phi`.
    fn scan_back<'s>(&self, stmts: &'s [guff::ast::Stmt]) -> G124Search<'s> {
        use guff::ast::Stmt;
        for s in stmts.iter().rev() {
            let mut s = s;
            while let Stmt::LabeledStmt(l) = s {
                s = &l.stmt;
            }
            if let Some(def) = self.direct_write(s) {
                return G124Search::Found(def);
            }
            if let Stmt::BlockStmt(b) = s {
                match self.scan_back(&b.list) {
                    G124Search::NotFound => continue,
                    r => return r,
                }
            }
            if self.writes_in(guff::walk::stmt_ref(s)) {
                return G124Search::Unknown;
            }
        }
        G124Search::NotFound
    }

    /// Whether control can leave `stmts` other than by falling off its end
    /// into the code after it: the list ends in a terminating statement (Go
    /// spec: `return`, `panic(…)`, an `if`/`else`, `switch` with `default` or
    /// `select` whose branches all terminate, a `for` with no condition) and
    /// holds no `break` / `continue` (which could leave towards an enclosing
    /// loop first, or out of that `for` / `switch`). go/ssa merges no
    /// definition from such a block.
    fn never_falls_through(&self, stmts: &[guff::ast::Stmt]) -> bool {
        if !stmts.last().is_some_and(|s| self.is_terminating(s)) {
            return false;
        }
        let mut branches = false;
        for s in stmts {
            guff::walk::preorder_prune(guff::walk::stmt_ref(s), |n| {
                match n {
                    NodeRef::FuncLit(_) => return false,
                    NodeRef::BranchStmt(b) if matches!(b.tok, Token::BREAK | Token::CONTINUE) => {
                        branches = true;
                    }
                    _ => {}
                }
                !branches
            });
        }
        !branches
    }

    /// Go spec "terminating statements", without the `break` condition (the
    /// caller refuses any `break` / `continue` in the list).
    fn is_terminating(&self, s: &guff::ast::Stmt) -> bool {
        use guff::ast::Stmt;
        let list_ends = |l: &[Stmt]| l.last().is_some_and(|s| self.is_terminating(s));
        match s {
            Stmt::ReturnStmt(_) => true,
            Stmt::ExprStmt(e) => matches!(&e.x, Expr::CallExpr(c)
                if code::call_name_is(self.pass, &c.fun, "panic")),
            Stmt::BlockStmt(b) => list_ends(&b.list),
            Stmt::LabeledStmt(l) => self.is_terminating(&l.stmt),
            Stmt::IfStmt(st) => {
                list_ends(&st.body.list)
                    && st.else_.as_deref().is_some_and(|e| self.is_terminating(e))
            }
            Stmt::ForStmt(st) => st.cond.is_none(),
            Stmt::SwitchStmt(st) => {
                let mut default = false;
                st.body.list.iter().all(|c| match c {
                    Stmt::CaseClause(cc) => {
                        default |= cc.list.is_empty();
                        list_ends(&cc.body)
                    }
                    _ => false,
                }) && default
            }
            Stmt::TypeSwitchStmt(st) => {
                let mut default = false;
                st.body.list.iter().all(|c| match c {
                    Stmt::CaseClause(cc) => {
                        default |= cc.list.is_empty();
                        list_ends(&cc.body)
                    }
                    _ => false,
                }) && default
            }
            Stmt::SelectStmt(st) => st.body.list.iter().all(|c| match c {
                Stmt::CommClause(cc) => list_ends(&cc.body),
                _ => false,
            }),
            _ => false,
        }
    }

    fn scan_back_opt<'s>(&self, s: Option<&'s guff::ast::Stmt>) -> G124Search<'s> {
        match s {
            Some(s) => self.scan_back(std::slice::from_ref(s)),
            None => G124Search::NotFound,
        }
    }

    fn direct_write<'s>(&self, s: &'s guff::ast::Stmt) -> Option<G124Def<'s>> {
        use guff::ast::Stmt;
        match s {
            Stmt::AssignStmt(a) => {
                let k = a.lhs.iter().position(|l| self.is_obj(l))?;
                let plain = matches!(a.tok, Some(Token::ASSIGN | Token::DEFINE));
                Some(if plain && a.lhs.len() == a.rhs.len() {
                    G124Def::Value(&a.rhs[k])
                } else {
                    G124Def::Opaque
                })
            }
            Stmt::DeclStmt(d) => {
                let Decl::GenDecl(g) = &d.decl else {
                    return None;
                };
                for spec in &g.specs {
                    let Spec::ValueSpec(vs) = spec else {
                        continue;
                    };
                    let Some(k) = vs.names.iter().position(|n| object_of(self.pass, n) == Some(self.obj))
                    else {
                        continue;
                    };
                    return Some(if vs.values.is_empty() {
                        G124Def::Zero
                    } else if vs.values.len() == vs.names.len() {
                        G124Def::Value(&vs.values[k])
                    } else {
                        G124Def::Opaque
                    });
                }
                None
            }
            _ => None,
        }
    }

    /// Whether anything under `node` assigns the variable on a path that can
    /// fall out of `node` (blocks and clauses that end in `return` /
    /// `panic` are skipped).
    fn writes_in(&self, node: NodeRef<'_>) -> bool {
        let mut found = false;
        guff::walk::preorder_prune(node, |n| {
            if found {
                return false;
            }
            match n {
                NodeRef::BlockStmt(b) if self.never_falls_through(&b.list) => return false,
                NodeRef::CaseClause(c) if self.never_falls_through(&c.body) => return false,
                NodeRef::CommClause(c) if self.never_falls_through(&c.body) => return false,
                NodeRef::AssignStmt(a) => found |= a.lhs.iter().any(|l| self.is_obj(l)),
                NodeRef::ValueSpec(vs) => {
                    found |= vs.names.iter().any(|id| object_of(self.pass, id) == Some(self.obj))
                }
                NodeRef::RangeStmt(r) => {
                    found |= r.key.as_ref().is_some_and(|k| self.is_obj(k))
                        || r.value.as_ref().is_some_and(|v| self.is_obj(v))
                }
                NodeRef::IncDecStmt(s) => found |= self.is_obj(&s.x),
                _ => {}
            }
            !found
        });
        found
    }

    fn in_stmt<'s>(&self, s: &'s guff::ast::Stmt, pos: u32) -> G124Search<'s> {
        use guff::ast::Stmt;
        let opt_contains = |o: &Option<Box<Stmt>>| o.as_deref().is_some_and(|s| g124_stmt_contains(s, pos));
        match s {
            Stmt::BlockStmt(b) => self.in_list(&b.list, pos),
            Stmt::LabeledStmt(l) => self.in_stmt(&l.stmt, pos),
            Stmt::IfStmt(st) => {
                if opt_contains(&st.init) {
                    return self.in_stmt(st.init.as_deref().unwrap(), pos);
                }
                let r = if g124_contains(pos, st.body.lbrace, st.body.rbrace) {
                    self.in_list(&st.body.list, pos)
                } else if opt_contains(&st.else_) {
                    self.in_stmt(st.else_.as_deref().unwrap(), pos)
                } else {
                    G124Search::NotFound
                };
                match r {
                    G124Search::NotFound => self.scan_back_opt(st.init.as_deref()),
                    r => r,
                }
            }
            Stmt::ForStmt(st) => {
                if opt_contains(&st.init) {
                    return self.in_stmt(st.init.as_deref().unwrap(), pos);
                }
                let r = if g124_contains(pos, st.body.lbrace, st.body.rbrace) {
                    self.in_list(&st.body.list, pos)
                } else if opt_contains(&st.post) {
                    self.in_stmt(st.post.as_deref().unwrap(), pos)
                } else {
                    G124Search::NotFound
                };
                if !matches!(r, G124Search::NotFound) {
                    return r;
                }
                // The loop header merges the entry with the back edge.
                let in_loop = self.writes_in(NodeRef::BlockStmt(&st.body))
                    || st.post.as_deref().is_some_and(|p| self.writes_in(guff::walk::stmt_ref(p)));
                if in_loop {
                    return G124Search::Unknown;
                }
                self.scan_back_opt(st.init.as_deref())
            }
            Stmt::RangeStmt(st) => {
                if !g124_contains(pos, st.body.lbrace, st.body.rbrace) {
                    // The range operand is evaluated once, before the loop.
                    return G124Search::NotFound;
                }
                match self.in_list(&st.body.list, pos) {
                    G124Search::NotFound => {}
                    r => return r,
                }
                let key_or_value = st.key.as_ref().is_some_and(|k| self.is_obj(k))
                    || st.value.as_ref().is_some_and(|v| self.is_obj(v));
                // Each iteration assigns the key / value afresh (a load with
                // no position), so that, not a merge, reaches the body.
                if key_or_value {
                    return G124Search::Found(G124Def::Opaque);
                }
                if self.writes_in(NodeRef::BlockStmt(&st.body)) {
                    return G124Search::Unknown;
                }
                G124Search::NotFound
            }
            Stmt::SwitchStmt(st) => {
                if opt_contains(&st.init) {
                    return self.in_stmt(st.init.as_deref().unwrap(), pos);
                }
                match self.in_clauses(&st.body.list, pos) {
                    G124Search::NotFound => self.scan_back_opt(st.init.as_deref()),
                    r => r,
                }
            }
            Stmt::TypeSwitchStmt(st) => {
                if opt_contains(&st.init) {
                    return self.in_stmt(st.init.as_deref().unwrap(), pos);
                }
                if g124_stmt_contains(&st.assign, pos) {
                    return match self.in_stmt(&st.assign, pos) {
                        G124Search::NotFound => self.scan_back_opt(st.init.as_deref()),
                        r => r,
                    };
                }
                match self.in_clauses(&st.body.list, pos) {
                    G124Search::NotFound => {}
                    r => return r,
                }
                match self.scan_back(std::slice::from_ref(&*st.assign)) {
                    G124Search::NotFound => self.scan_back_opt(st.init.as_deref()),
                    r => r,
                }
            }
            Stmt::SelectStmt(st) => self.in_clauses(&st.body.list, pos),
            _ => G124Search::NotFound,
        }
    }

    /// The use is in one `case` of a switch or select. Earlier clauses do
    /// not reach it (`fallthrough` is refused up front).
    fn in_clauses<'s>(&self, clauses: &'s [guff::ast::Stmt], pos: u32) -> G124Search<'s> {
        use guff::ast::Stmt;
        for c in clauses {
            if !g124_stmt_contains(c, pos) {
                continue;
            }
            match c {
                Stmt::CaseClause(cc) => {
                    if cc.body.iter().any(|s| g124_stmt_contains(s, pos)) {
                        return self.in_list(&cc.body, pos);
                    }
                    return G124Search::NotFound;
                }
                Stmt::CommClause(cc) => {
                    if let Some(comm) = cc.comm.as_deref() {
                        if g124_stmt_contains(comm, pos) {
                            return self.in_stmt(comm, pos);
                        }
                    }
                    if cc.body.iter().any(|s| g124_stmt_contains(s, pos)) {
                        return match self.in_list(&cc.body, pos) {
                            G124Search::NotFound => self.scan_back_opt(cc.comm.as_deref()),
                            r => r,
                        };
                    }
                    return G124Search::NotFound;
                }
                _ => return G124Search::Unknown,
            }
        }
        // The use is in the switch tag or a case expression: evaluated
        // before any clause body runs.
        G124Search::NotFound
    }
}

fn check_g112_composite(
    pass: &Pass<'_>,
    file: &File,
    state: &mut Option<G112FileState>,
    lit: &CompositeLit,
    enabled: &HashSet<&'static str>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !enabled.contains("G112") {
        return;
    }
    let Some(ty) = lit.ty.as_ref() else {
        return;
    };
    let is_server = match type_name_of(pass, ty) {
        Some(name) => is_http_server_type_name(&name),
        None => match ty.as_ref() {
            Expr::SelectorExpr(sel) => {
                sel.sel.name == "Server"
                    && matches!(
                        sel.x.as_ref(),
                        Expr::Ident(id) if imported_pkg_path(pass, id).as_deref() == Some("net/http")
                    )
            }
            _ => false,
        },
    };
    if !is_server {
        return;
    }
    if composite_has_timeout_field(pass, lit) {
        return;
    }
    // `timeoutAssignedLater`: the variable or field the literal is bound to
    // gets a read timeout assigned after the literal's End().
    let state = state.get_or_insert_with(|| g112_file_state(pass, file));
    let end = lit.rbrace.0 as u32 + 1;
    let assigned_later = state
        .bound_lits
        .get(&(lit.lbrace.0 as u32))
        .and_then(|obj| state.timeout_assigns.get(obj))
        .is_some_and(|ps| ps.iter().any(|&p| p > end));
    if !assigned_later {
        // `NewIssue(node, …)` on the CompositeLit: its Pos() is the type, not
        // the `{`.
        pending.push((composite_lit_pos(lit), lit.rbrace.0 as u32, format!("G112: {G112_WHAT}")));
    }
}

/// Upstream `findTempDirArgs`: string `/tmp` path, `os.TempDir()`, or nested Join/concat.
fn find_temp_dir_args(pass: &Pass<'_>, suspect: &Expr) -> bool {
    // gosec v2.30.0 `tempPathValue`: a string constant (named, `"/tmp/"+"x"`,
    // parenthesized, converted) first, then `GetString`.
    if let Some(s) = const_string_value(pass, suspect).or_else(|| string_lit_from_expr(suspect)) {
        return g303_tmp_pattern().is_match(&s);
    }
    if let Expr::CallExpr(call) = suspect {
        // `argCalls` / `nestedCalls` are `ContainsPkgCallExpr` upstream.
        if let Some((pkg, name)) = resolve_pkg_qualified_call(pass, call) {
            if pkg == "os" && name == "TempDir" {
                return true;
            }
            if (pkg == "path" || pkg == "path/filepath") && name == "Join" && !call.args.is_empty()
            {
                return find_temp_dir_args(pass, &call.args[0]);
            }
        }
    }
    if let Expr::BinaryExpr(be) = suspect {
        // `GetBinaryExprOperands(be)[0]`: the leftmost operand that is not
        // itself a BinaryExpr. The inner sums are never resolved as a whole,
        // so `"/tm" + "p/" + name` does not match.
        let mut leftmost = be.x.as_ref();
        while let Expr::BinaryExpr(inner) = leftmost {
            leftmost = inner.x.as_ref();
        }
        return find_temp_dir_args(pass, leftmost);
    }
    false
}

fn g107_url_tainted(pass: &Pass<'_>, arg: &Expr) -> bool {
    // Upstream gosec `ResolveVar` only inspects *ast.Ident URL args; calls,
    // selectors, and binary exprs (e.g. `srv.URL+"/x"`, `fmt.Sprintf(...)`)
    // are not flagged.
    let Expr::Ident(ident) = arg else {
        return false;
    };
    // Literal URL via const folding elsewhere is handled by Const below.
    if string_lit_from_expr(arg).is_some() {
        return false;
    }
    let Some(obj) = object_of(pass, ident) else {
        return true;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    match artifacts.objects.get(obj) {
        // const url = "…" is safe.
        ObjectData::Const(_) => false,
        // Vars (package-level, params, locals): treat as tainted.
        // DEFERRED: local string-lit init TryResolve (upstream marks those safe).
        ObjectData::Var(_) => true,
        _ => true,
    }
}

fn check_g109_assign(
    pass: &Pass<'_>,
    assign: &AssignStmt,
    atoi_vars: &mut HashSet<ObjectId>,
) {
    for expr in &assign.rhs {
        let Expr::CallExpr(call) = expr else {
            continue;
        };
        // `integer_overflow`'s `calls` list is `ContainsPkgCallExpr` upstream.
        let Some((pkg, name)) = resolve_pkg_qualified_call(pass, call) else {
            continue;
        };
        if pkg != G109_ATOI.0 || name != G109_ATOI.1 {
            continue;
        }
        if let Some(Expr::Ident(id)) = assign.lhs.first() {
            if id.name != "_" {
                if let Some(obj) = object_of(pass, id) {
                    atoi_vars.insert(obj);
                }
            }
        }
    }
}

fn check_g109_call(
    pass: &Pass<'_>,
    call: &CallExpr,
    atoi_vars: &HashSet<ObjectId>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    // int16(x) / int32(x) conversions.
    let Expr::Ident(fun) = call.fun.as_ref() else {
        return;
    };
    if fun.name != "int16" && fun.name != "int32" {
        return;
    }
    let Some(arg) = call.args.first() else {
        return;
    };
    let Expr::Ident(id) = arg else {
        return;
    };
    let Some(obj) = object_of(pass, id) else {
        return;
    };
    if atoi_vars.contains(&obj) {
        pending.push((call.pos().0 as u32, call.end().0 as u32, format!("G109: {G109_WHAT}")));
    }
}

fn check_g109(pass: &Pass<'_>, enabled: &HashSet<&'static str>, pending: &mut Vec<(u32, u32, String)>) {
    if !enabled.contains("G109") {
        return;
    }
    let mut atoi_vars: HashSet<ObjectId> = HashSet::new();
    // First pass: collect Atoi results; second: flag conversions.
    // Upstream walks in source order with stateful PassedValues; a two-pass
    // scan is equivalent for the common same-function pattern.
    for file in pass.files() {
        preorder(NodeRef::File(file), |n| {
            if let NodeRef::AssignStmt(a) = n {
                check_g109_assign(pass, a, &mut atoi_vars);
            }
            true
        });
    }
    for file in pass.files() {
        preorder(NodeRef::File(file), |n| {
            if let NodeRef::CallExpr(c) = n {
                check_g109_call(pass, c, &atoi_vars, pending);
            }
            true
        });
    }
}

/// The node the parser would hang off an identifier's `Obj.Decl`, for the two
/// kinds `TryResolve`'s switch knows how to walk.
enum DeclNode<'a> {
    Assign(&'a AssignStmt),
    Value(&'a ValueSpec),
}

/// One file's view of gosec's `ast.Ident.Obj` graph, which is what
/// `resolve.go` walks.
///
/// Upstream reads the **parser's** per-file object resolution, so an
/// identifier whose declaration lives in another file of the same package has
/// `Obj == nil`, and `resolveIdent` calls that *resolved* (returns true).
/// guff's type information is package-wide and would happily follow the link,
/// reporting where gosec is silent — so the lookup is deliberately file-local:
/// a definition this file does not contain is a miss, and a miss means
/// "no Obj".
struct FileDecls<'a> {
    file: &'a guff::ast::File,
    /// Defining-ident position → its declaration, when `TryResolve` handles it.
    decls: HashMap<u32, DeclNode<'a>>,
    /// Every object defined in this file. A hit here without an entry in
    /// `decls` is a parameter, a range clause, a type switch … — an
    /// `Obj.Decl` the switch does not cover, so `TryResolve` returns false.
    defined_here: HashSet<u32>,
    /// `(lbrace, rbrace_end)` of every function body, in preorder. Upstream's
    /// `getEnclosingBodyStart` keeps the **last** enclosing match, which for a
    /// preorder walk is the innermost one.
    bodies: Vec<(u32, u32)>,
}

impl<'a> FileDecls<'a> {
    fn build(pass: &Pass<'_>, file: &'a guff::ast::File) -> Self {
        let mut out = FileDecls {
            file,
            decls: HashMap::new(),
            defined_here: HashSet::new(),
            bodies: Vec::new(),
        };
        let Some(info) = pass.types_info() else {
            return out;
        };
        preorder(NodeRef::File(file), |n| {
            match n {
                NodeRef::Ident(id) => {
                    if info.defs.contains_key(&id.id) {
                        out.defined_here.insert(id.pos().0 as u32);
                    }
                }
                NodeRef::AssignStmt(a) => {
                    if a.tok == Some(Token::DEFINE) {
                        for lhs in &a.lhs {
                            if let Expr::Ident(id) = lhs {
                                out.decls.insert(id.pos().0 as u32, DeclNode::Assign(a));
                            }
                        }
                    }
                }
                NodeRef::ValueSpec(vs) => {
                    for id in &vs.names {
                        out.decls.insert(id.pos().0 as u32, DeclNode::Value(vs));
                    }
                }
                NodeRef::FuncDecl(fd) => {
                    if let Some(body) = fd.body.as_ref() {
                        out.bodies
                            .push((body.lbrace.0 as u32, body.rbrace.0 as u32 + 1));
                    }
                }
                NodeRef::FuncLit(fl) => {
                    out.bodies
                        .push((fl.body.lbrace.0 as u32, fl.body.rbrace.0 as u32 + 1));
                }
                _ => {}
            }
            true
        });
        out
    }

    /// `getEnclosingBodyStart`: the `{` of the innermost function body around
    /// `pos`, or `None` when there is none.
    fn enclosing_body_start(&self, pos: u32) -> Option<u32> {
        self.bodies
            .iter()
            .filter(|(lo, hi)| *lo <= pos && pos < *hi)
            .next_back()
            .map(|(lo, _)| *lo)
    }
}

/// Port of gosec's `TryResolve` (`resolve.go`): can this expression be reduced
/// to a compile-time constant by walking declarations?
///
/// Since v2.30.0 any expression go/types recorded a constant value for is
/// resolved first. Past that, the node kinds absent from upstream's switch —
/// `SelectorExpr`, `ParenExpr`, `UnaryExpr`, … — fall through to `false`, so
/// the list here is exhaustive on purpose and `_ => false` is the upstream
/// default, not a gap.
fn try_resolve(pass: &Pass<'_>, decls: &FileDecls<'_>, expr: &Expr, depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    // gosec v2.30.0: the type checker already knows the value of a constant
    // expression — another package's constant (`os.DevNull`), a typed
    // constant conversion, a parenthesized constant.
    if const_value(pass, expr).is_some() {
        return true;
    }
    match expr {
        Expr::BasicLit(_) => true,
        Expr::CompositeLit(lit) => {
            !lit.elts.is_empty()
                && lit
                    .elts
                    .iter()
                    .all(|e| try_resolve(pass, decls, e, depth + 1))
        }
        Expr::Ident(id) => resolve_ident(pass, decls, id, depth),
        Expr::CallExpr(call) => builder_string_is_const(pass, decls.file, call, &mut |a| {
            try_resolve(pass, decls, a, depth + 1)
        }),
        Expr::BinaryExpr(b) => {
            try_resolve(pass, decls, &b.x, depth + 1) && try_resolve(pass, decls, &b.y, depth + 1)
        }
        Expr::KeyValueExpr(kv) => {
            try_resolve(pass, decls, &kv.key, depth + 1)
                && try_resolve(pass, decls, &kv.value, depth + 1)
        }
        Expr::IndexExpr(ix) => try_resolve(pass, decls, &ix.x, depth + 1),
        Expr::SliceExpr(sl) => try_resolve(pass, decls, &sl.x, depth + 1),
        _ => false,
    }
}

/// gosec v2.29.0 `resolveCallExpr`: `b.String()` on a local `strings.Builder`
/// or `bytes.Buffer` resolves when every value written to `b` in this file
/// resolves (`builderWritesAreConst`). Any other call does not.
///
/// `resolve` is the caller's `TryResolve`; guff has two (G202's and the
/// `FileDecls` one), and each recurses through its own.
fn builder_string_is_const(
    pass: &Pass<'_>,
    file: &File,
    call: &CallExpr,
    resolve: &mut dyn FnMut(&Expr) -> bool,
) -> bool {
    // `builderStringReceiver`.
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return false;
    };
    if sel.sel.name != "String" || !call.args.is_empty() {
        return false;
    }
    let Expr::Ident(recv) = &*sel.x else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(typ) = pass.types_info().and_then(|i| i.types.get(&recv.id)).map(|tv| tv.typ) else {
        return false;
    };
    // `isStringBuilderType`: a pointer is looked through, an alias is not.
    let typ = match artifacts.types.get(typ) {
        TypeData::Pointer(p) => p.elem(),
        _ => typ,
    };
    if !matches!(artifacts.types.get(typ), TypeData::Named(_))
        || !(code::type_with_name(pass, typ, "strings.Builder")
            || code::type_with_name(pass, typ, "bytes.Buffer"))
    {
        return false;
    }
    let Some(obj) = code::object_of(pass, recv) else {
        return false;
    };
    // Only local builders: a package-level one may be written elsewhere.
    let pkg_scope = obj.pkg(&artifacts.objects).map(|p| artifacts.packages.get(p).scope());
    if pkg_scope.is_some() && obj.parent(&artifacts.objects) == pkg_scope {
        return false;
    }

    // `builderWritesAreConst`.
    let is_obj = |id: &Ident| code::object_of(pass, id) == Some(obj);
    let mut all_refs: HashSet<u32> = HashSet::new();
    let mut accounted: HashSet<u32> = HashSet::new();
    let mut safe = true;
    preorder(NodeRef::File(file), |n| {
        match n {
            NodeRef::Ident(id) if is_obj(id) => {
                all_refs.insert(id.id);
            }
            NodeRef::ValueSpec(vs) => {
                for name in &vs.names {
                    if is_obj(name) {
                        accounted.insert(name.id);
                    }
                }
            }
            NodeRef::AssignStmt(a) if a.tok == Some(Token::DEFINE) => {
                for (i, lhs) in a.lhs.iter().enumerate() {
                    let Expr::Ident(id) = lhs else { continue };
                    if !is_obj(id) {
                        continue;
                    }
                    accounted.insert(id.id);
                    // Only an empty composite literal is a known-empty start.
                    let empty = a.lhs.len() == a.rhs.len() && {
                        let mut e = &a.rhs[i];
                        if let Expr::UnaryExpr(u) = e {
                            if u.op == Token::AND {
                                e = &u.x;
                            }
                        }
                        matches!(e, Expr::CompositeLit(cl) if cl.elts.is_empty())
                    };
                    if !empty {
                        safe = false;
                    }
                }
            }
            NodeRef::CallExpr(c) => {
                if let Expr::SelectorExpr(s) = &*c.fun {
                    if let Expr::Ident(r) = &*s.x {
                        if is_obj(r) {
                            accounted.insert(r.id);
                            match s.sel.name.as_str() {
                                "WriteString" | "WriteByte" | "WriteRune" | "Write" => {
                                    if !c.args.iter().all(|a| resolve(a)) {
                                        safe = false;
                                    }
                                }
                                "String" | "Len" | "Cap" | "Reset" | "Grow" => {}
                                _ => safe = false,
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        true
    });
    safe && all_refs.is_subset(&accounted)
}

/// `resolveIdent`: only `ast.Var` objects are followed; everything else
/// (constants, functions, types) counts as resolved.
fn resolve_ident(pass: &Pass<'_>, decls: &FileDecls<'_>, id: &Ident, depth: u32) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    let Some(obj) = code::object_of(pass, id) else {
        return true; // no Obj
    };
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return true; // Obj.Kind != ast.Var
    }
    let decl_pos = obj.pos(&artifacts.objects);
    if !decls.defined_here.contains(&decl_pos) {
        return true; // declared in another file of the package: no Obj
    }
    match decls.decls.get(&decl_pos) {
        Some(DeclNode::Assign(a)) => {
            !a.rhs.is_empty() && a.rhs.iter().all(|e| try_resolve(pass, decls, e, depth + 1))
        }
        Some(DeclNode::Value(vs)) => {
            !vs.values.is_empty()
                && vs
                    .values
                    .iter()
                    .all(|e| try_resolve(pass, decls, e, depth + 1))
        }
        // A parameter, a receiver, a range clause …: `Obj.Decl` is a node
        // `TryResolve` does not handle.
        None => false,
    }
}

/// G204 — subprocess launched with a variable.
///
/// A pass of its own because it needs [`FileDecls`]. Everything else in this
/// file decides from the call alone.
const G305_WHAT: &str = "File traversal when extracting zip/tar archive";

/// `argTypes`, spelled the way `types.Type.String()` spells them — package
/// *paths*, not names.
const G305_ARG_TYPES: &[&str] = &["*archive/zip.File", "*archive/tar.Header"];

/// The type of `x` in `x.Name`, which is what `getArchiveBaseType` answers.
fn g305_selector_base_type(pass: &Pass<'_>, sel: &SelectorExpr) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = info.types.get(&sel.x.id())?.typ;
    Some(type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    ))
}

/// `getArchiveBaseType`: a `.Name` selector, or a variable short-declared from
/// one.
///
/// The second arm is the whole reason the rule works on real extractors, which
/// all read `header.Name` into a local before joining it. Upstream stops at the
/// *defining* `:=` (`id.Pos() == v.Pos()`), takes the right-hand side at the
/// same index, and requires it to be a selector — a multi-value right-hand side
/// has no expression at index 1, so it answers nothing.
fn g305_archive_base_type(pass: &Pass<'_>, file: &File, expr: &Expr) -> Option<String> {
    match expr {
        Expr::SelectorExpr(sel) => g305_selector_base_type(pass, sel),
        Expr::Ident(id) => {
            let obj = code::object_of(pass, id)?;
            let artifacts = pass.pkg().type_artifacts.as_ref()?;
            if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
                return None;
            }
            let decl_pos = obj.pos(&artifacts.objects);
            let mut found: Option<String> = None;
            let mut done = false;
            preorder(NodeRef::File(file), |n| {
                if done {
                    return false;
                }
                let NodeRef::AssignStmt(a) = n else {
                    return true;
                };
                if a.tok != Some(Token::DEFINE) {
                    return true;
                }
                for (i, lhs) in a.lhs.iter().enumerate() {
                    let Expr::Ident(lid) = lhs else {
                        continue;
                    };
                    if lid.name_pos.0 as u32 != decl_pos || code::object_of(pass, lid) != Some(obj)
                    {
                        continue;
                    }
                    if let Some(Expr::SelectorExpr(sel)) = a.rhs.get(i) {
                        found = g305_selector_base_type(pass, sel);
                    }
                    done = true;
                    return false;
                }
                true
            });
            found
        }
        _ => None,
    }
}

/// G125 — gosec v2.30.0 `rules/url_join.go`: a `url.JoinPath` element that
/// is not known to be escaped.
///
/// Two call lists, two lookups, as upstream. `url.JoinPath(base, elem...)` is a
/// `ContainsPkgCallExpr` match ([`g125_pkg_call`]: by *name* through this
/// file's imports, so a dot import is silent and a bare `JoinPath` in a
/// `package url` file is not) and only `Args[1:]` are path segments. The method
/// form is `ContainsCallExpr` on the receiver's *type string* — `GetCallInfo`'s
/// shapes, which is what [`g202_recv_type`] ports: a variable declared in
/// another file, an index expression or a method call's result has no type
/// string there, so upstream is silent on those too. One issue per call, at
/// the call, however many elements are unsafe.
fn check_g125_call(pass: &Pass<'_>, file: &File, call: &CallExpr, pending: &mut Vec<(u32, u32, String)>) {
    let name = match &*call.fun {
        Expr::SelectorExpr(sel) => &sel.sel.name,
        Expr::Ident(id) => &id.name,
        _ => return,
    };
    if name != "JoinPath" {
        return;
    }
    let elems: &[Expr] = if g125_pkg_call(pass, file, call)
        .is_some_and(|(pkg, _)| pkg == "net/url")
    {
        call.args.get(1..).unwrap_or(&[])
    } else if matches!(&*call.fun, Expr::SelectorExpr(sel)
        if g202_recv_type(pass, file, &sel.x).is_some_and(|t| t == "*net/url.URL" || t == "net/url.URL"))
    {
        &call.args
    } else {
        return;
    };
    if elems.iter().all(|e| g125_is_escaped(pass, file, e)) {
        return;
    }
    pending.push((
        call.pos().0 as u32,
        call.end().0 as u32,
        "G125: Potential path traversal via unescaped url.JoinPath element".to_string(),
    ));
}

/// `ContainsPkgCallExpr` as gosec v2.30.0 answers it, name for name.
///
/// `getCallInfo` gives a bare `f(…)` the *current package's* name as its
/// selector, and a `x.f(…)` whose `x` is not a variable declared in this file
/// the identifier's own name; `GetImportPath` then looks that name up among
/// this file's imports — the alias, or `importName` (the last path segment,
/// the one before it for a `vN` suffix). So in a `package url` file that
/// imports `net/url`, a local `JoinPath(b, v)` *is* `url.JoinPath` and a local
/// `PathEscape(v)` *is* the escaper. [`resolve_pkg_qualified_call`] asks the
/// type checker instead and answers neither; the other rules still use it.
fn g125_pkg_call(pass: &Pass<'_>, file: &File, call: &CallExpr) -> Option<(String, String)> {
    let (selector, name) = match &*call.fun {
        Expr::Ident(id) => (file.name.name.as_str(), &id.name),
        Expr::SelectorExpr(sel) => {
            let Expr::Ident(x) = sel.x.as_ref() else {
                return None;
            };
            if is_same_file_var(pass, file, x) {
                // A type string: it contains a `.`, never a call-list key.
                return None;
            }
            (x.name.as_str(), &sel.sel.name)
        }
        _ => return None,
    };
    let path = file.imports.iter().find_map(|imp| {
        let path = unquote_import(&imp.path.value);
        let imported = match &imp.name {
            Some(n) if n.name == "_" => return None,
            Some(n) => n.name.as_str(),
            None => gosec_import_name(path),
        };
        (imported == selector).then_some(path)
    })?;
    Some((path.to_string(), name.clone()))
}

/// gosec's `importName`: the last path segment, or the one before it when the
/// last matches `v[0-9]+$`.
fn gosec_import_name(path: &str) -> &str {
    let mut parts = path.rsplit('/');
    let last = parts.next().unwrap_or(path);
    // `v[0-9]+$` is unanchored at the start: `apiv2` counts as a version.
    let digits = last.trim_end_matches(|c: char| c.is_ascii_digit());
    let is_version = digits.len() < last.len() && digits.ends_with('v');
    match parts.next() {
        Some(prev) if is_version => prev,
        _ => last,
    }
}

/// `expr.Obj != nil && expr.Obj.Kind == ast.Var`: a variable the parser
/// resolved *in this file*.
fn is_same_file_var(pass: &Pass<'_>, file: &File, id: &Ident) -> bool {
    let Some(obj) = code::object_of(pass, id) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return false;
    }
    let pos = obj.pos(&artifacts.objects);
    pos >= file.file_start.0 as u32 && pos <= file.file_end.0 as u32
}

/// gosec v2.30.0 `urlJoin.isEscaped`. A non-string literal and a non-`+`
/// binary expression answer `false` outright; a call that is not
/// `url.PathEscape` (and every other node) still gets the constant check, so
/// `strings.ToUpper("a")` is unsafe but `string(rune(65))` is not.
fn g125_is_escaped(pass: &Pass<'_>, file: &File, e: &Expr) -> bool {
    match e {
        Expr::BasicLit(lit) => return lit.kind == Some(Token::STRING),
        Expr::ParenExpr(p) => return g125_is_escaped(pass, file, &p.x),
        Expr::CallExpr(c) => {
            if g125_pkg_call(pass, file, c)
                .is_some_and(|(pkg, name)| pkg == "net/url" && name == "PathEscape")
            {
                return true;
            }
        }
        Expr::BinaryExpr(b) => {
            return b.op == Token::ADD && g125_is_escaped(pass, file, &b.x) && g125_is_escaped(pass, file, &b.y);
        }
        _ => {}
    }
    const_value(pass, e).is_some()
}

/// G305 — file traversal when extracting a zip or tar archive.
///
/// `filepath.Join`/`path.Join` with an argument that came off a
/// `*archive/zip.File` or a `*archive/tar.Header`. That is the whole rule:
/// there is no attempt to see whether the result is checked afterwards, which
/// is why every real extractor carries a `//nolint:gosec` over the join — and
/// why three of beats' looked like *unused* directives while this rule was
/// missing.
fn check_g305_call(pass: &Pass<'_>, file: &File, call: &CallExpr, pending: &mut Vec<(u32, u32, String)>) {
    if !g304_call_is(pass, call, G304_JOIN_CALLS) {
        return;
    }
    for arg in &call.args {
        let Some(base) = g305_archive_base_type(pass, file, arg) else {
            continue;
        };
        if G305_ARG_TYPES.contains(&base.as_str()) {
            // `ctx.NewIssue(n, …)`: the call, and only one per call.
            pending.push((
                call.pos().0 as u32,
                call.end().0 as u32,
                format!("G305: {G305_WHAT}"),
            ));
            return;
        }
    }
}

/// G304 — a file read whose path is not a compile-time constant.
///
/// Port of securego/gosec v2.27.1 `rules/readfile.go`. The rule is a call list
/// plus two side maps, and the maps are what make it more than "the argument is
/// a variable": a path that came out of `filepath.Clean` (or `Rel`, or
/// `EvalSymlinks`) is trusted, whether it is written inline or assigned to a
/// variable first, and a `filepath.Join` of a literal base with a cleaned name
/// is trusted as a pair.
///
/// Upstream keeps both maps on the rule instance, so they are filled in AST
/// visit order and a call that precedes its assignment does not see it. One
/// preorder over each file, in order, is the same thing.
const G304_CALLS: &[(&str, &str)] = &[
    ("io/ioutil", "ReadFile"),
    ("os", "ReadFile"),
    ("os", "Open"),
    ("os", "OpenFile"),
    ("os", "Create"),
];

const G304_JOIN_CALLS: &[(&str, &str)] = &[("path/filepath", "Join"), ("path", "Join")];

const G304_CLEAN_CALLS: &[(&str, &str)] = &[
    ("path/filepath", "Clean"),
    ("path/filepath", "Rel"),
    ("path/filepath", "EvalSymlinks"),
];

const G304_WHAT: &str = "Potential file inclusion via variable";

/// What `isSafeJoin` needs to know about a recorded `filepath.Join` call, split
/// so the answer can be given later: whether a cleaned *variable* was one of
/// the arguments depends on assignments that may not have been seen yet.
#[derive(Default)]
struct G304Join {
    /// A literal, or an identifier that resolves to one.
    has_base_dir: bool,
    /// A `Clean`/`Rel`/`EvalSymlinks` call written inline.
    direct_clean: bool,
    /// Identifier arguments that did not resolve; each is a cleaned path if it
    /// is in the cleaned set when the question is asked.
    idents: Vec<guff_types::ObjectId>,
}

impl G304Join {
    fn is_safe(&self, cleaned: &HashSet<guff_types::ObjectId>) -> bool {
        let has_clean = self.direct_clean || self.idents.iter().any(|o| cleaned.contains(o));
        self.has_base_dir && has_clean
    }
}

/// G304's three lists — the read calls, `Join`, and `Clean`/`Rel`/`EvalSymlinks`
/// — are all `ContainsPkgCallExpr` upstream, so the receiver has to be the
/// package identifier itself. See [`resolve_pkg_qualified_call`].
fn g304_call_is(pass: &Pass<'_>, call: &CallExpr, list: &[(&str, &str)]) -> bool {
    match resolve_pkg_qualified_call(pass, call) {
        Some((pkg, name)) => list.iter().any(|(p, n)| *p == pkg && *n == name),
        None => false,
    }
}

/// `isJoinFunc`: a `Join` with at least one argument that is not a constant.
fn g304_join_is_tainted(pass: &Pass<'_>, decls: &FileDecls<'_>, call: &CallExpr) -> bool {
    if !g304_call_is(pass, call, G304_JOIN_CALLS) {
        return false;
    }
    for arg in &call.args {
        match arg {
            Expr::BinaryExpr(b) => {
                if g304_binary_has_var(pass, decls, b) {
                    return true;
                }
            }
            Expr::Ident(id) => {
                if g304_is_unresolved_var(pass, decls, id) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// `FindVarIdentities`: does this concatenation mention a variable that is not
/// a compile-time constant?
fn g304_binary_has_var(pass: &Pass<'_>, decls: &FileDecls<'_>, bin: &BinaryExpr) -> bool {
    if let Expr::Ident(right) = &*bin.y {
        if g304_is_unresolved_var(pass, decls, right) {
            return true;
        }
    }
    match &*bin.x {
        Expr::BinaryExpr(left) => g304_binary_has_var(pass, decls, left),
        Expr::Ident(left) => g304_is_unresolved_var(pass, decls, left),
        _ => false,
    }
}

fn g304_is_unresolved_var(pass: &Pass<'_>, decls: &FileDecls<'_>, id: &Ident) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(obj) = code::object_of(pass, id) else {
        return false;
    };
    matches!(artifacts.objects.get(obj), ObjectData::Var(_))
        && !try_resolve(pass, decls, &Expr::Ident(id.clone()), 0)
}

fn g304_summarize_join(pass: &Pass<'_>, decls: &FileDecls<'_>, call: &CallExpr) -> G304Join {
    let mut out = G304Join::default();
    for arg in &call.args {
        match arg {
            Expr::BasicLit(_) => out.has_base_dir = true,
            Expr::Ident(id) => {
                if try_resolve(pass, decls, &Expr::Ident(id.clone()), 0) {
                    out.has_base_dir = true;
                } else if let Some(obj) = code::object_of(pass, id) {
                    out.idents.push(obj);
                }
            }
            Expr::CallExpr(c) => {
                if g304_call_is(pass, c, G304_CLEAN_CALLS) {
                    out.direct_clean = true;
                }
            }
            _ => {}
        }
    }
    out
}

/// The left-hand identifier's object for `x := f(…)` / `x, _ := f(…)`, when the
/// right-hand side's first expression is a call matching `list`.
fn g304_tracked_assign<'a>(
    pass: &Pass<'_>,
    assign: &'a AssignStmt,
    list: &[(&str, &str)],
) -> Option<(guff_types::ObjectId, &'a CallExpr)> {
    let Expr::CallExpr(call) = assign.rhs.first()? else {
        return None;
    };
    if !g304_call_is(pass, call, list) {
        return None;
    }
    let Expr::Ident(ident) = assign.lhs.first()? else {
        return None;
    };
    let obj = code::object_of(pass, ident)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    matches!(artifacts.objects.get(obj), ObjectData::Var(_)).then_some((obj, call))
}

/// G102 — a listener bound to every interface.
///
/// A pass of its own because the address does not have to be written at the
/// call: `GetIdentStringValues` follows an identifier to its declaration and
/// reads the string literals there, which is how syncthing's
/// `cmd/infra/strelaypoolsrv` reports — it declares `listen = ":80"` at the top
/// of the file and hands the variable to both `tls.Listen` and `net.Listen`.
///
/// The resolution is the parser's, not the type checker's: upstream reads
/// `ident.Obj.Decl`, which is set only for an identifier declared in the same
/// file. [`FileDecls`] answers the same question the same way.
fn check_g102(pass: &Pass<'_>, enabled: &HashSet<&'static str>, pending: &mut Vec<(u32, u32, String)>) {
    if !enabled.contains("G102") {
        return;
    }
    for file in pass.files() {
        let decls = FileDecls::build(pass, file);
        preorder(NodeRef::File(file), |n| {
            if let NodeRef::CallExpr(call) = n {
                check_g102_call(pass, &decls, call, pending);
            }
            true
        });
    }
}

fn check_g102_call(
    pass: &Pass<'_>,
    decls: &FileDecls<'_>,
    call: &CallExpr,
    pending: &mut Vec<(u32, u32, String)>,
) {
    // `bind`'s `calls` list is `ContainsPkgCallExpr` upstream.
    let Some((pkg, name)) = resolve_pkg_qualified_call(pass, call) else {
        return;
    };
    if !G102_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        return;
    }
    // `net.Listen(network, address)` / `tls.Listen(network, address, …)`.
    //
    // Upstream also has a one-argument branch that reads the string arguments
    // of a *call* in position 0; both listeners take a network and an address,
    // so nothing well-typed reaches it.
    if call.args.len() < 2 {
        return;
    }
    let matched = g102_listen_address_values(pass, decls, &call.args[1])
        .iter()
        .any(|v| bind_all_pattern().is_match(v));
    if matched {
        pending.push((
            call.pos().0 as u32,
            call.end().0 as u32,
            "G102: Binds to all network interfaces".to_string(),
        ));
    }
}

/// gosec v2.30.0 `listenAddressValues`: a string constant, an identifier's
/// literal values, a parenthesized address, or the leading operand of `+`
/// (the host part of `":" + port`).
fn g102_listen_address_values(pass: &Pass<'_>, decls: &FileDecls<'_>, expr: &Expr) -> Vec<String> {
    if let Some(s) = const_string_value(pass, expr) {
        return vec![s];
    }
    match expr {
        Expr::Ident(id) => g102_ident_string_values(pass, decls, id),
        Expr::ParenExpr(p) => g102_listen_address_values(pass, decls, &p.x),
        Expr::BinaryExpr(be) if be.op == Token::ADD => {
            g102_listen_address_values(pass, decls, &be.x)
        }
        _ => Vec::new(),
    }
}

/// `GetIdentStringValues`: the string literals an identifier's declaration
/// gives it. One hop and no recursion — upstream's `GetString` accepts a
/// `BasicLit` and nothing else, so `addr := prefix + ":80"` resolves to nothing.
fn g102_ident_string_values(
    pass: &Pass<'_>,
    decls: &FileDecls<'_>,
    id: &Ident,
) -> Vec<String> {
    let mut out = Vec::new();
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return out;
    };
    let Some(obj) = code::object_of(pass, id) else {
        return out;
    };
    let decl_pos = obj.pos(&artifacts.objects);
    match decls.decls.get(&decl_pos) {
        Some(DeclNode::Value(spec)) => {
            for v in &spec.values {
                if let Some(s) = string_lit_from_expr(v) {
                    out.push(s);
                }
            }
        }
        Some(DeclNode::Assign(assign)) => {
            for v in &assign.rhs {
                if let Some(s) = string_lit_from_expr(v) {
                    out.push(s);
                }
            }
        }
        // A parameter, a range clause, a type switch …: `Obj.Decl` is a node
        // `getIdentStringValues` does not read.
        None => {}
    }
    out
}

/// G122 — a filesystem operation inside a `Walk`/`WalkDir` callback, on a path
/// derived from the one the walk handed in.
///
/// A pass of its own rather than a branch of [`check_call`] because the
/// callback does not have to be written at the call: it can be a function
/// declared anywhere in the package, or a local that was assigned one. Upstream
/// works on SSA, where both are the same `*ssa.Function` operand, and dedupes
/// findings by position — a callback named at three `Walk` calls is one
/// finding.
fn check_g122(pass: &Pass<'_>, enabled: &HashSet<&'static str>, pending: &mut Vec<(u32, u32, String)>) {
    if !enabled.contains("G122") {
        return;
    }
    // Package-level functions, from every file: the callback may be declared in
    // another one. Methods are skipped — a method value's SSA thunk takes the
    // receiver as parameter 0, so upstream's `isStringType(cb.Params[0])`
    // rejects it, and this list is what "is a callback" is answered from.
    let mut funcs: HashMap<guff_types::ObjectId, &guff::ast::FuncDecl> = HashMap::new();
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            if fd.recv.is_some() || fd.body.is_none() {
                continue;
            }
            if let Some(obj) = code::object_of(pass, &fd.name) {
                funcs.insert(obj, fd);
            }
        }
    }

    let mut seen: HashSet<u32> = HashSet::new();
    for file in pass.files() {
        // `cb := namedCallback` — in SSA the register simply *is* the function.
        let mut aliases: HashMap<guff_types::ObjectId, guff_types::ObjectId> = HashMap::new();
        preorder(NodeRef::File(file), |n| {
            match n {
                NodeRef::AssignStmt(assign) => {
                    if let (Some(Expr::Ident(lhs)), Some(Expr::Ident(rhs))) =
                        (assign.lhs.first(), assign.rhs.first())
                    {
                        g122_record_alias(pass, lhs, rhs, &funcs, &mut aliases);
                    }
                }
                NodeRef::ValueSpec(spec) => {
                    if let (Some(lhs), Some(Expr::Ident(rhs))) =
                        (spec.names.first(), spec.values.first())
                    {
                        g122_record_alias(pass, lhs, rhs, &funcs, &mut aliases);
                    }
                }
                NodeRef::CallExpr(call) => {
                    if let Some((pkg, name)) = resolve_pkg_call(pass, call) {
                        check_g122_walk_call(
                            pass, call, &pkg, &name, &funcs, &aliases, &mut seen, pending,
                        );
                    }
                }
                _ => {}
            }
            true
        });
    }
}

fn g122_record_alias(
    pass: &Pass<'_>,
    lhs: &Ident,
    rhs: &Ident,
    funcs: &HashMap<guff_types::ObjectId, &guff::ast::FuncDecl>,
    aliases: &mut HashMap<guff_types::ObjectId, guff_types::ObjectId>,
) {
    if lhs.name == "_" {
        return;
    }
    let (Some(lhs_obj), Some(rhs_obj)) = (code::object_of(pass, lhs), code::object_of(pass, rhs))
    else {
        return;
    };
    let target = aliases.get(&rhs_obj).copied().unwrap_or(rhs_obj);
    if funcs.contains_key(&target) {
        aliases.insert(lhs_obj, target);
    }
}

fn check_g304(pass: &Pass<'_>, enabled: &HashSet<&'static str>, pending: &mut Vec<(u32, u32, String)>) {
    if !enabled.contains("G304") {
        return;
    }
    let mut cleaned: HashSet<guff_types::ObjectId> = HashSet::new();
    let mut joined: HashMap<guff_types::ObjectId, G304Join> = HashMap::new();
    for file in pass.files() {
        let decls = FileDecls::build(pass, file);
        preorder(NodeRef::File(file), |n| {
            match n {
                NodeRef::AssignStmt(assign) => {
                    if let Some((obj, _)) = g304_tracked_assign(pass, assign, G304_CLEAN_CALLS) {
                        cleaned.insert(obj);
                    }
                    if let Some((obj, call)) = g304_tracked_assign(pass, assign, G304_JOIN_CALLS) {
                        joined.insert(obj, g304_summarize_join(pass, &decls, call));
                    }
                }
                NodeRef::CallExpr(call) => {
                    check_g304_call(pass, &decls, call, &cleaned, &joined, pending);
                }
                _ => {}
            }
            true
        });
    }
}

fn check_g304_call(
    pass: &Pass<'_>,
    decls: &FileDecls<'_>,
    call: &CallExpr,
    cleaned: &HashSet<guff_types::ObjectId>,
    joined: &HashMap<guff_types::ObjectId, G304Join>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if !g304_call_is(pass, call, G304_CALLS) {
        return;
    }
    let Some(path_arg) = call.args.first() else {
        return;
    };
    let report = |pending: &mut Vec<(u32, u32, String)>| {
        pending.push((
            call.pos().0 as u32,
            call.end().0 as u32,
            format!("G304: {G304_WHAT}"),
        ));
    };
    match path_arg {
        // `os.Open(filepath.Clean(p))` is trusted; `os.Open(filepath.Join(a, b))`
        // is judged as a pair before it is judged as a call.
        Expr::CallExpr(inner) => {
            if g304_call_is(pass, inner, G304_CLEAN_CALLS) {
                return;
            }
            if g304_call_is(pass, inner, G304_JOIN_CALLS) {
                if g304_summarize_join(pass, decls, inner).is_safe(cleaned) {
                    return;
                }
                if g304_join_is_tainted(pass, decls, inner) {
                    report(pending);
                }
            }
        }
        Expr::BinaryExpr(bin) => {
            if g304_binary_has_var(pass, decls, bin) {
                report(pending);
            }
        }
        Expr::Ident(id) => {
            let Some(obj) = code::object_of(pass, id) else {
                return;
            };
            let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
                return;
            };
            if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
                return;
            }
            // A variable assigned from `Join` is judged by that call, and the
            // `Clean` set wins over it — upstream asks `isFilepathClean` first.
            if let Some(join) = joined.get(&obj) {
                if cleaned.contains(&obj) || join.is_safe(cleaned) {
                    return;
                }
                report(pending);
                return;
            }
            if try_resolve(pass, decls, path_arg, 0) || cleaned.contains(&obj) {
                return;
            }
            report(pending);
        }
        _ => {}
    }
}

fn check_g204(pass: &Pass<'_>, enabled: &HashSet<&'static str>, pending: &mut Vec<(u32, u32, String)>) {
    if !enabled.contains("G204") {
        return;
    }
    for file in pass.files() {
        let decls = FileDecls::build(pass, file);
        preorder(NodeRef::File(file), |n| {
            if let NodeRef::CallExpr(call) = n {
                check_g204_call(pass, &decls, call, pending);
            }
            true
        });
    }
}

fn check_g204_call(
    pass: &Pass<'_>,
    decls: &FileDecls<'_>,
    call: &CallExpr,
    pending: &mut Vec<(u32, u32, String)>,
) {
    // `subproc`'s `calls` list is `ContainsPkgCallExpr` upstream.
    let Some((pkg, name)) = resolve_pkg_qualified_call(pass, call) else {
        return;
    };
    if !G204_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        return;
    }
    // `isContext` matches on the *written* selector, not the resolved import
    // path: only a call spelled `exec.CommandContext` drops its first argument.
    let is_context = matches!(
        call.fun.as_ref(),
        Expr::SelectorExpr(sel)
            if sel.sel.name == "CommandContext"
                && matches!(sel.x.as_ref(), Expr::Ident(x) if x.name == "exec")
    );
    let args: &[Expr] = if is_context && !call.args.is_empty() {
        &call.args[1..]
    } else {
        &call.args
    };

    let artifacts = pass.pkg().type_artifacts.as_ref();
    for (i, arg) in args.iter().enumerate() {
        if let Expr::Ident(id) = arg {
            let Some(artifacts) = artifacts else { continue };
            let Some(obj) = code::object_of(pass, id) else {
                continue;
            };
            let ObjectData::Var(var) = artifacts.objects.get(obj) else {
                continue; // only *types.Var arguments are considered
            };
            if i == 0 {
                if var.is_field() {
                    continue;
                }
                // Declared before the enclosing body's `{`: a parameter or a
                // receiver, which upstream exempts in the executable-name slot.
                let ident_pos = id.pos().0 as u32;
                if decls
                    .enclosing_body_start(ident_pos)
                    .is_some_and(|start| obj.pos(&artifacts.objects) < start)
                {
                    continue;
                }
            }
            if !try_resolve(pass, decls, arg, 0) {
                pending.push((
                    call.pos().0 as u32,
                    call.end().0 as u32,
                    "G204: Subprocess launched with variable".to_string(),
                ));
                return;
            }
        } else if !try_resolve(pass, decls, arg, 0) {
            pending.push((
                call.pos().0 as u32,
                call.end().0 as u32,
                "G204: Subprocess launched with a potential tainted input or cmd arguments"
                    .to_string(),
            ));
            return;
        }
    }
}

fn is_g110_reader_call(pass: &Pass<'_>, call: &CallExpr) -> bool {
    if resolve_pkg_qualified_call(pass, call).is_some_and(|(pkg, name)| {
        G110_READER_CALLS
            .iter()
            .any(|(p, n)| *p == pkg && *n == name)
    }) {
        return true;
    }

    // archive/zip.File.Open is a method call rather than a package function.
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return false;
    };
    if sel.sel.name != "Open" {
        return false;
    }
    type_name_of(pass, sel.x.as_ref()).is_some_and(|name| {
        let bare = name.strip_prefix('*').unwrap_or(&name);
        bare == "archive/zip.File"
    })
}

fn check_g110(pass: &Pass<'_>, enabled: &HashSet<&'static str>, pending: &mut Vec<(u32, u32, String)>) {
    if !enabled.contains("G110") {
        return;
    }

    let mut reader_vars: HashSet<ObjectId> = HashSet::new();
    for file in pass.files() {
        preorder(NodeRef::File(file), |n| {
            match n {
                NodeRef::AssignStmt(assign) => {
                    for (index, rhs) in assign.rhs.iter().enumerate() {
                        let Expr::CallExpr(call) = rhs else {
                            continue;
                        };
                        if !is_g110_reader_call(pass, call) {
                            continue;
                        }
                        let Some(Expr::Ident(id)) = assign.lhs.get(index) else {
                            continue;
                        };
                        if id.name != "_" {
                            if let Some(obj) = object_of(pass, id) {
                                reader_vars.insert(obj);
                            }
                        }
                    }
                }
                NodeRef::CallExpr(call) => {
                    let is_copy =
                        resolve_pkg_qualified_call(pass, call).is_some_and(|(pkg, name)| {
                            G110_COPY_CALLS
                                .iter()
                                .any(|(p, n)| *p == pkg && *n == name)
                        });
                    if is_copy {
                        if let Some(Expr::Ident(src)) = call.args.get(1) {
                            if object_of(pass, src)
                                .is_some_and(|obj| reader_vars.contains(&obj))
                            {
                                pending.push((
                                    call.pos().0 as u32,
                                    call.end().0 as u32,
                                    format!("G110: {G110_WHAT}"),
                                ));
                            }
                        }
                    }
                }
                _ => {}
            }
            true
        });
    }
}

fn result_type_errors(pass: &Pass<'_>, typ: guff_types::TypeId) -> Vec<bool> {
    let artifacts = match pass.pkg().type_artifacts.as_ref() {
        Some(a) => a,
        None => return vec![false],
    };
    match artifacts.types.get(typ) {
        TypeData::Tuple(t) => (0..t.len())
            .map(|i| {
                t.at(i)
                    .typ(&artifacts.objects)
                    .is_some_and(|rt| code::type_with_name(pass, rt, "error"))
            })
            .collect(),
        _ => vec![code::type_with_name(pass, typ, "error")],
    }
}

fn errors_by_arg(pass: &Pass<'_>, call: &CallExpr) -> Vec<bool> {
    let info = match pass.types_info() {
        Some(i) => i,
        None => return vec![false],
    };
    let Some(tav) = info.types.get(&call.id) else {
        return vec![false];
    };
    result_type_errors(pass, tav.typ)
}

const G104_TEXT: &str = "G104: Errors unhandled";

/// Default G104 call list from securego/gosec `rules/errors.go`.
fn g104_default_allows(selector: &str, name: &str) -> bool {
    match selector {
        "bytes.Buffer" | "strings.Builder" => {
            matches!(name, "Write" | "WriteByte" | "WriteRune" | "WriteString")
        }
        "fmt" => matches!(
            name,
            "Print" | "Printf" | "Println" | "Fprint" | "Fprintf" | "Fprintln"
        ),
        "io.PipeWriter" => name == "CloseWithError",
        "hash.Hash" => name == "Write",
        "os" => name == "Unsetenv",
        "rand" => name == "Read",
        _ => false,
    }
}

/// `CallList.ContainsCallExpr` over G104's list.
///
/// The key is what `getCallInfo` reads off the *syntax*, not the callee: the
/// receiver's type string for the shapes [`g202_recv_type`] knows, otherwise an
/// identifier's own name, and the current package's name for a bare `f()`. So
/// `rand.Read` is allowed whichever `rand` it is, a renamed `f.Println` is not,
/// and neither is a method on a call or index expression. Only a leading `*` is
/// stripped: nothing asks whether a type *implements* `hash.Hash`, so a
/// `hash.Hash64` is reported.
fn g104_allowed(pass: &Pass<'_>, file: &File, call: &CallExpr, opts: &G104Options) -> bool {
    let (selector, name) = match &*call.fun {
        Expr::Ident(id) => (file.name.name.clone(), id.name.as_str()),
        Expr::SelectorExpr(sel) => {
            let selector = match sel.x.as_ref() {
                Expr::Ident(x) if !is_same_file_var(pass, file, x) => Some(x.name.clone()),
                recv => g202_recv_type(pass, file, recv),
            };
            let Some(selector) = selector else {
                return false;
            };
            (selector, sel.sel.name.as_str())
        }
        _ => return false,
    };
    let bare = selector.strip_prefix('*').unwrap_or(&selector);
    g104_default_allows(bare, name)
        || opts
            .allow
            .iter()
            .any(|(pkg, funcs)| pkg == bare && funcs.iter().any(|f| f == name))
}

/// `returnsError`: the index of the first result whose type prints as `error`.
fn g104_error_index(pass: &Pass<'_>, call: &CallExpr) -> Option<usize> {
    errors_by_arg(pass, call).iter().position(|&e| e)
}

/// G104 on an expression statement. `go` and `defer` are not in upstream's
/// node set, and neither is a parenthesized call.
fn check_g104_call(
    pass: &Pass<'_>,
    file: &File,
    call: &CallExpr,
    opts: &G104Options,
    pending: &mut Vec<(u32, u32, String)>,
) {
    if g104_error_index(pass, call).is_some() && !g104_allowed(pass, file, call, opts) {
        // `NewIssue(n, …)` where n is the ExprStmt, whose Pos() is the call's,
        // which is the callee's — not the `(`.
        pending.push((call.pos().0 as u32, call.end().0 as u32, G104_TEXT.to_string()));
    }
}

/// G104 on an assignment, which upstream looks at only under
/// `config.global.audit`. The result index is compared with the *whole* left
/// side, so `_, err = f(), g()` asks about `_` for both calls; and a listed
/// call is passed over while one that returns no error ends the statement.
fn check_g104_assign(
    pass: &Pass<'_>,
    file: &File,
    stmt: &AssignStmt,
    opts: &G104Options,
    pending: &mut Vec<(u32, u32, String)>,
) {
    for rhs in &stmt.rhs {
        let Expr::CallExpr(call) = rhs else {
            continue;
        };
        if g104_allowed(pass, file, call, opts) {
            continue;
        }
        let Some(lhs) = g104_error_index(pass, call).and_then(|i| stmt.lhs.get(i)) else {
            return;
        };
        if matches!(lhs, Expr::Ident(id) if id.name == "_") {
            let end = node_end(NodeRef::AssignStmt(stmt));
            pending.push((stmt.lhs[0].pos().0 as u32, end.0 as u32, G104_TEXT.to_string()));
            return;
        }
    }
}

/// `traversal.matchCallExpr`: the pattern is matched against the source
/// spelling of the call with one literal argument, for each of them. Nothing is
/// resolved, so any `http` counts and an import alias or a raw string does not.
fn check_g111(pattern: &Regex, call: &CallExpr, pending: &mut Vec<(u32, u32, String)>) {
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return;
    };
    let Expr::Ident(x) = &*sel.x else {
        return;
    };
    let matches = call.args.iter().any(|arg| {
        matches!(arg, Expr::BasicLit(lit)
            if pattern.is_match(&format!("{}.{}({})", x.name, sel.sel.name, lit.value)))
    });
    if matches {
        pending.push((
            call.pos().0 as u32,
            call.end().0 as u32,
            "G111: Potential directory traversal".to_string(),
        ));
    }
}

fn check_call(
    pass: &Pass<'_>,
    call: &CallExpr,
    enabled: &HashSet<&'static str>,
    perms: &FilePermOptions,
    pending: &mut Vec<(u32, u32, String)>,
) {
    // Every rule reached from here is a `MatchCallByPackage` /
    // `ContainsPkgCallExpr` rule upstream, so the receiver has to be the
    // package identifier itself — see [`resolve_pkg_qualified_call`].
    let Some((pkg, name)) = resolve_pkg_qualified_call(pass, call) else {
        return;
    };
    for rule in RULES {
        if !enabled.contains(rule.id) || rule.calls.is_empty() {
            continue;
        }
        if rule.calls.iter().any(|(p, n)| *p == pkg && *n == name) {
            // G114 is package-level `http.ListenAndServe` only — not
            // `(*http.Server).ListenAndServe` (gin Run/RunTLS).
            if rule.id == "G114" && !is_pkg_sel_call(pass, call) {
                continue;
            }
            pending.push((
                call.pos().0 as u32,
                call.end().0 as u32,
                format!("{}: {}", rule.id, rule.call_what),
            ));
        }
    }

    // G204 needs the file's declarations, so it runs as its own pass over the
    // files (`check_g204`) rather than from here.

    if enabled.contains("G301") && G301_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        if let Some(mode_arg) = call.args.last() {
            let bad = is_os_mode_perm(mode_arg)
                || file_mode_value(pass, mode_arg).is_some_and(|m| !mode_is_subset(m, perms.g301));
            if bad {
                pending.push((
                    call.pos().0 as u32,
                    call.end().0 as u32,
                    format!(
                        "G301: Expect directory permissions to be {} or less",
                        format_octal_mode(perms.g301)
                    ),
                ));
            }
        }
    }

    if enabled.contains("G302") && G302_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        if let Some(mode_arg) = call.args.last() {
            let bad = is_os_mode_perm(mode_arg)
                || file_mode_value(pass, mode_arg).is_some_and(|m| !mode_is_subset(m, perms.g302));
            if bad {
                pending.push((
                    call.pos().0 as u32,
                    call.end().0 as u32,
                    format!(
                        "G302: Expect file permissions to be {} or less",
                        format_octal_mode(perms.g302)
                    ),
                ));
            }
        }
    }

    if enabled.contains("G306") && G306_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        if let Some(mode_arg) = call.args.last() {
            let bad = is_os_mode_perm(mode_arg)
                || file_mode_value(pass, mode_arg).is_some_and(|m| !mode_is_subset(m, perms.g306));
            if bad {
                pending.push((
                    call.pos().0 as u32,
                    call.end().0 as u32,
                    format!(
                        "G306: Expect WriteFile permissions to be {} or less",
                        format_octal_mode(perms.g306)
                    ),
                ));
            }
        }
    }

    if enabled.contains("G403") && G403_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        // crypto/rsa.GenerateKey(random, bits)
        if call.args.len() >= 2 {
            // gosec v2.30.0 `rsaKeyBits`: an Int constant (`const bits =
            // 1024`, `1<<10`) via `Int64Val` — same shape as `fileModeValue`.
            if let Some(bits) = file_mode_value(pass, &call.args[1]) {
                if bits < G403_MIN_BITS {
                    pending.push((
                        call.pos().0 as u32,
                        call.end().0 as u32,
                        format!("G403: RSA keys should be at least {G403_MIN_BITS} bits"),
                    ));
                }
            }
        }
    }

    if enabled.contains("G303") && G303_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        if !call.args.is_empty() && find_temp_dir_args(pass, &call.args[0]) {
            pending.push((call.pos().0 as u32, call.end().0 as u32, format!("G303: {G303_WHAT}")));
        }
    }

    if enabled.contains("G107") && G107_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        // Only package-level `http.Get` / `http.Post` / … — not methods like
        // `Header.Get` (gin context.go FP).
        if is_pkg_sel_call(pass, call)
            && !call.args.is_empty()
            && g107_url_tainted(pass, &call.args[0])
        {
            pending.push((call.pos().0 as u32, call.end().0 as u32, format!("G107: {G107_WHAT}")));
        }
    }

    if enabled.contains("G203") && G203_CALLS.iter().any(|(p, n)| *p == pkg && *n == name) {
        // gosec v2.30.0: an argument is safe when go/types knows its constant
        // value (`tv.Value != nil`), not only when it is an `*ast.BasicLit`.
        let has_non_lit = call.args.iter().any(|a| const_value(pass, a).is_none());
        if has_non_lit {
            pending.push((call.pos().0 as u32, call.end().0 as u32, format!("G203: {G203_WHAT}")));
        }
    }
}

fn check_imports(
    pass: &Pass<'_>,
    enabled: &HashSet<&'static str>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::GenDecl(gd) = decl else {
                continue;
            };
            for spec in &gd.specs {
                let Spec::ImportSpec(imp) = spec else {
                    continue;
                };
                let path = unquote_import(&imp.path.value);
                let is_blank = imp.name.as_ref().map(|n| n.name == "_").unwrap_or(false);
                for rule in RULES {
                    if !enabled.contains(rule.id) {
                        continue;
                    }
                    if rule.blank_import_only && !is_blank {
                        continue;
                    }
                    for (blocked, desc) in rule.imports {
                        if *blocked == path {
                            // Both the blocklist rules and G108 report the
                            // ImportSpec node, whose Pos() is the local name
                            // when there is one. `_ "net/http/pprof"` reports
                            // at the `_`, not at the path literal.
                            pending
                                .push((
                            import_spec_pos(imp),
                            node_end(NodeRef::ImportSpec(imp)).0 as u32,
                            format!("{}: {}", rule.id, desc),
                        ));
                        }
                    }
                }
            }
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "gosec requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<GosecOptions>("gosec")
        .cloned()
        .unwrap_or_default();
    let enabled = enabled_rules(&opts);

    let mut pending: Vec<(u32, u32, String)> = Vec::new();
    check_imports(pass, &enabled, &mut pending);
    check_g101(pass, &enabled, &opts, &mut pending);
    crate::gosec_g117::check_g117(pass, &enabled, &opts, &mut pending);
    check_g109(pass, &enabled, &mut pending);
    check_g110(pass, &enabled, &mut pending);
    check_g124_store_roots(pass, &enabled, &mut pending);
    check_g204(pass, &enabled, &mut pending);
    check_g102(pass, &enabled, &mut pending);
    check_g122(pass, &enabled, &mut pending);
    check_g304(pass, &enabled, &mut pending);
    crate::gosec_g601::check_g601(pass, &enabled, &opts, &mut pending);
    crate::gosec_ssa::check_ssa_analyzers(pass, &enabled, &mut pending);

    let files = pass.files();
    let g402_safe_default = enabled.contains("G402") && {
        let (major, minor) = crate::gosec_g601::parse_major_minor(
            &crate::gosec_g601::gosec_go_version(pass, &opts),
        );
        major > 1 || (major == 1 && minor >= 18)
    };
    // As for G101, an invalid pattern falls back to the default; upstream dies.
    let g111 = enabled.contains("G111").then(|| {
        Regex::new(&opts.g111.pattern)
            .unwrap_or_else(|_| Regex::new(G111_PATTERN).expect("G111 default pattern"))
    });
    let mut visits = VisitNodes::new(pending.len());
    for file in files {
        let mut g112_state: Option<G112FileState> = None;
        let g402 = G402Ctx { pass, files, file, safe_default: g402_safe_default };
        preorder(NodeRef::File(file), |n| {
            match n {
                NodeRef::CallExpr(call) => {
                    check_call(pass, call, &enabled, &opts.file_perms, &mut pending);
                    if let Some(pattern) = &g111 {
                        check_g111(pattern, call, &mut pending);
                    }
                    if enabled.contains("G305") {
                        check_g305_call(pass, file, call, &mut pending);
                    }
                    if enabled.contains("G125") {
                        check_g125_call(pass, file, call, &mut pending);
                    }
                }
                NodeRef::CompositeLit(lit) => {
                    check_g402_composite(&g402, lit, &enabled, &mut pending);
                    check_g112_composite(pass, file, &mut g112_state, lit, &enabled, &mut pending);
                    check_g124_composite(pass, lit, &enabled, &mut pending);
                }
                NodeRef::ExprStmt(stmt) => {
                    // Upstream gosec G104 only visits AssignStmt + ExprStmt
                    // (not `go`/`defer`); match that node set for parity.
                    if let Expr::CallExpr(call) = &stmt.x {
                        if enabled.contains("G104") {
                            check_g104_call(pass, file, call, &opts.g104, &mut pending);
                        }
                        if enabled.contains("G202") {
                            check_g202_call(pass, file, call, &mut pending);
                            check_g202_ident_query(pass, files, file, call, &mut pending);
                        }
                        if enabled.contains("G201") {
                            check_g201_call(pass, file, call, &mut pending);
                        }
                    }
                }
                NodeRef::AssignStmt(stmt) => {
                    if opts.g104.audit && enabled.contains("G104") {
                        check_g104_assign(pass, file, stmt, &opts.g104, &mut pending);
                    }
                    check_g402_assign(&g402, stmt, &enabled, &mut pending);
                    // G202's node set is the same two statements, and it looks
                    // at the calls on an assignment's right-hand side.
                    if enabled.contains("G202") {
                        for rhs in &stmt.rhs {
                            if let Expr::CallExpr(call) = rhs {
                                check_g202_call(pass, file, call, &mut pending);
                                check_g202_ident_query(pass, files, file, call, &mut pending);
                                // `Match` returns at the first SQL call,
                                // whether or not its query is reported.
                                if g202_query_arg(pass, file, call).is_some() {
                                    break;
                                }
                            }
                        }
                    }
                    if enabled.contains("G201") {
                        for rhs in &stmt.rhs {
                            let Expr::CallExpr(call) = rhs else {
                                continue;
                            };
                            // `sqlStrFormat.Match` has a branch `sqlStrConcat`
                            // does not: the SQL call can be the *receiver* of
                            // the assigned call, which is how
                            // `err := db.QueryRow(q).Scan(&x)` is reached. Both
                            // branches `return` upstream — on the *first* SQL
                            // call found, issue or not — so one assignment
                            // yields at most one finding however many database
                            // calls it holds.
                            let mut matched = false;
                            if let Expr::SelectorExpr(sel) = &*call.fun {
                                if let Expr::CallExpr(inner) = &*sel.x {
                                    matched = check_g201_call(pass, file, inner, &mut pending);
                                }
                            }
                            if matched || check_g201_call(pass, file, call, &mut pending) {
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
            visits.record(n, pending.len());
            true
        });
    }
    let pending = in_report_order(pending, &visits, files);

    let min_severity = threshold_score(&opts.severity);
    let min_confidence = threshold_score(&opts.confidence);
    let nosec_ranges = NosecRanges::build(pass, &opts.nosec);
    let go_cache = guff_runner::default_go_cache_dir().ok();
    for (pos, end, msg) in pending {
        if dropped_as_cgo_output(pass.fset(), pos, go_cache.as_deref()) {
            continue;
        }
        let rule = msg.split(':').next().unwrap_or("");
        let start_pos = pass.fset().position(guff::position::Pos(pos as i64));
        let end_line = pass
            .fset()
            .position(guff::position::Pos(end.max(pos) as i64))
            .line;
        // `show-ignored`: a suppressed finding stays in the output.
        if !opts.nosec.show_ignored
            && nosec_ranges.suppresses(&start_pos.filename, start_pos.line, end_line, rule)
        {
            continue;
        }
        let (severity, confidence) = issue_scores(rule, &msg);
        if min_severity.is_some_and(|min| severity < min)
            || min_confidence.is_some_and(|min| confidence < min)
        {
            continue;
        }
        // golangci reads gosec's `Line` back: `"N"` leaves `LineRange` nil,
        // `"N-M"` becomes `LineRange{N, M}` and so `SourceLines` N..=M. An AST
        // rule's `issue.New` writes `"N-M"` when its node spans lines
        // (`GetLine`, physical lines via `token.File.Line`); the SSA and taint
        // analyzers' `newIssue` always write the one line of their `pos`, even
        // where guff keeps a wider node for `#nosec` (G124's literal).
        let raw_start_line = pass.fset().position_for(guff::position::Pos(pos as i64), false).line;
        let raw_end_line = pass
            .fset()
            .position_for(guff::position::Pos(end.max(pos) as i64), false)
            .line;
        let line_range = (raw_end_line != raw_start_line && !reported_by_analyzer(rule)).then_some(
            guff_analysis::LineRange { from: raw_start_line, to: raw_end_line },
        );
        pass.report(Diagnostic {
            pos,
            message: msg,
            severity: severity.as_str().to_string(),
            line_range,
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

/// The node being visited when each finding of `run`'s walk was pushed, for the
/// rules that report somewhere else than at the node they match: G402 at a
/// field's value inside the literal, G201/G202 at the query expression of the
/// statement — which can be on an earlier line, or in another file.
struct VisitNodes {
    /// `pending[..first]` came from the whole-file passes, whose rules report
    /// at the node they match.
    first: usize,
    /// One entry per `pending[first..]`.
    nodes: Vec<VisitNode>,
}

/// `(pos, end, is a statement)`.
type VisitNode = (u32, u32, bool);

impl VisitNodes {
    fn new(first: usize) -> Self {
        Self { first, nodes: Vec::new() }
    }

    /// Notes `n` for whatever was pushed since the last call.
    fn record(&mut self, n: NodeRef<'_>, pushed: usize) {
        let missing = pushed - self.first - self.nodes.len();
        if missing == 0 {
            return;
        }
        let stmt = matches!(n, NodeRef::ExprStmt(_) | NodeRef::AssignStmt(_));
        let node = (node_pos(n).0 as u32, node_end(n).0 as u32, stmt);
        self.nodes.extend(std::iter::repeat_n(node, missing));
    }
}

/// Puts the findings in the order gosec appends them, which decides what
/// golangci keeps: `uniq-by-line` (on by default) leaves the first finding of a
/// line, `max-same-issues` the first three of a text.
///
/// gosec walks each file once and offers every node to all the AST rules
/// (`astVisitor.Visit`), so an enclosing node's findings come before those of
/// the nodes inside it; the SSA and taint analyzers run after the last file
/// (`CheckRules`, then `CheckAnalyzers`). Two rules on one node, and two
/// analyzers, have no order upstream — both sets are built by ranging over a
/// map — and keep the order they were collected in.
fn in_report_order(
    pending: Vec<(u32, u32, String)>,
    visits: &VisitNodes,
    files: &[File],
) -> Vec<(u32, u32, String)> {
    let mut keyed: Vec<_> = pending
        .into_iter()
        .enumerate()
        .map(|(i, finding)| {
            let rule = finding.2.split(':').next().unwrap_or("");
            if reported_by_analyzer(rule) {
                return ((true, 0, 0, Reverse(0), false), finding);
            }
            let (pos, end, stmt) = i
                .checked_sub(visits.first)
                .map_or((finding.0, finding.1, false), |i| visits.nodes[i]);
            let file = files
                .iter()
                .position(|f| (f.file_start.0..=f.file_end.0).contains(&(pos as i64)))
                .unwrap_or(files.len());
            // Preorder: by start, the wider node first. Only an `ExprStmt` and
            // its own expression share both ends.
            ((false, file, pos, Reverse(end), !stmt), finding)
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, finding)| finding).collect()
}

/// Rules gosec reports from an `analysis.Analyzer` (`analyzers/` and
/// `taint/`, gosec v2.30.0's `analyzerslist.go`) rather than an AST rule.
/// Their `newIssue` takes a `token.Pos`, so `Line` is always a single line.
fn reported_by_analyzer(rule: &str) -> bool {
    matches!(
        rule,
        "G113" | "G115" | "G118" | "G119" | "G120" | "G121" | "G122" | "G123" | "G124"
            | "G407" | "G408" | "G602"
    ) || rule.starts_with("G7")
}

/// gosec names an issue by the **physical** file — `fobj.Name()` in
/// `issue.New`, `file.Name()` in the SSA analyzers' `newIssue` — not the
/// `//line`-adjusted one every other linter reports. For a file that imports
/// "C" the physical file is cmd/cgo's output under GOCACHE, and golangci's Cgo
/// processor drops every issue there. So no gosec finding in a cgo file
/// survives, AST rules and SSA analyzers alike, while the package's other
/// files are reported as usual (beats' `fileorigin_darwin.go`: a G115 guff
/// reported through the `//line` mapping).
fn dropped_as_cgo_output(
    fset: &guff::position::FileSet,
    pos: u32,
    go_cache: Option<&std::path::Path>,
) -> bool {
    let physical = fset.position_for(guff::position::Pos(pos as i64), false);
    guff_runner::is_under_go_cache(std::path::Path::new(&physical.filename), go_cache)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "gosec",
        doc: "Inspects source code for security problems",
        url: "https://github.com/securego/gosec",
        run: run as RunFn,
        // AST/types-info rules still produce useful findings when guff's
        // typechecker marks a package ill-typed (e.g. gin interface assign
        // FPs). Match golangci/gosec which runs against go/types-clean packages.
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file cmd/cgo wrote under GOCACHE whose `//line` directive maps it back
    /// to the source file: the adjusted position is the source, the physical
    /// one is the cache — and the physical one decides.
    #[test]
    fn a_finding_in_cgo_output_is_dropped_by_its_physical_file() {
        let fset = guff::position::FileSet::new();
        let cache = std::path::Path::new("/home/u/.cache/go-build");
        let cgo = fset.add_file("/home/u/.cache/go-build/ab/abcd-d.cgo1.go", -1, 100);
        cgo.set_lines(vec![0, 20, 40, 60, 80]);
        cgo.add_line_info(20, "/src/p/fileorigin_darwin.go", 95);
        let plain = fset.add_file("/src/p/b.go", -1, 100);
        plain.set_lines(vec![0, 20, 40]);

        let in_cgo = (cgo.base() + 45) as u32;
        let in_plain = (plain.base() + 25) as u32;
        // The adjusted position is the hand-written file, which is what the
        // other linters report and why the drop has to look past it.
        assert_eq!(
            fset.position(guff::position::Pos(in_cgo as i64)).filename,
            "/src/p/fileorigin_darwin.go"
        );
        assert!(dropped_as_cgo_output(&fset, in_cgo, Some(cache)));
        assert!(!dropped_as_cgo_output(&fset, in_plain, Some(cache)));
        // Without a known GOCACHE nothing is dropped (golangci: `goCacheDir == ""`).
        assert!(!dropped_as_cgo_output(&fset, in_cgo, None));
    }

    #[test]
    fn includes_filters_rules() {
        let opts = GosecOptions {
            includes: vec!["G501".into()],
            ..Default::default()
        };
        let e = enabled_rules(&opts);
        assert!(e.contains("G501"));
        assert!(!e.contains("G103"));
        assert!(!e.contains("G404"));
        assert!(!e.contains("G102"));
        assert!(!e.contains("G101"));
        assert!(!e.contains("G104"));
        assert!(!e.contains("G204"));
    }

    #[test]
    fn excludes_removes_rules() {
        let opts = GosecOptions {
            excludes: vec![
                "G501".into(),
                "G505".into(),
                "G102".into(),
                "G101".into(),
                "G104".into(),
            ],
            ..Default::default()
        };
        let e = enabled_rules(&opts);
        assert!(!e.contains("G501"));
        assert!(!e.contains("G505"));
        assert!(!e.contains("G102"));
        assert!(!e.contains("G101"));
        assert!(!e.contains("G104"));
        assert!(e.contains("G103"));
        assert!(e.contains("G204"));
    }

    #[test]
    fn split_fq_handles_dotted_paths() {
        let (pkg, name) = split_fq_name("golang.org/x/crypto/md4.New").unwrap();
        assert_eq!(pkg, "golang.org/x/crypto/md4");
        assert_eq!(name, "New");
    }

    #[test]
    fn bind_all_matches_upstream_addrs() {
        let re = bind_all_pattern();
        assert!(re.is_match("0.0.0.0:8080"));
        assert!(re.is_match(":8080"));
        assert!(re.is_match("0.0.0.0"));
        assert!(!re.is_match("127.0.0.1:8080"));
        assert!(!re.is_match("localhost:8080"));
    }

    #[test]
    fn g101_entropy_flags_hex_password_not_secret() {
        let rt = G101Rt::new(&crate::options::G101Options::default());
        assert!(rt.is_high_entropy_string("f62e5bcda4fae4f82370da0c6f20697b8f8447ef"));
        assert!(!rt.is_high_entropy_string("secret"));
        assert!(rt.cred_name_match("password"));
        assert!(rt.cred_name_match("apiKey"));
        assert!(!rt.cred_name_match("username"));
        assert_eq!(
            rt.is_secret_pattern("AKIAI44QH8DHBEXAMPLE"),
            Some("AWS API Key")
        );
        assert_eq!(
            rt.is_secret_pattern("ghp_iR54dhCYg9Tfmoywi9xLmmKZrrnAw438BYh3"),
            Some("GitHub personal access token")
        );
    }

    #[test]
    fn g101_config_overrides_name_pattern() {
        let opts = crate::options::G101Options {
            pattern: "(?i)example".into(),
            ..Default::default()
        };
        let rt = G101Rt::new(&opts);
        // `pattern` replaces the default list outright — upstream assigns, not appends.
        assert!(rt.cred_name_match("exampleToken"));
        assert!(!rt.cred_name_match("password"));
    }

    #[test]
    fn g101_ignore_entropy_skips_the_gate() {
        let low_entropy = "aaaaaaaaaaaaaaaa";
        let strict = G101Rt::new(&crate::options::G101Options::default());
        assert!(!strict.entropy_ok(low_entropy));
        let relaxed = G101Rt::new(&crate::options::G101Options {
            ignore_entropy: true,
            ..Default::default()
        });
        assert!(relaxed.entropy_ok(low_entropy));
    }

    #[test]
    fn g101_entropy_threshold_is_configurable() {
        let value = "f62e5bcda4fae4f82370da0c6f20697b8f8447ef";
        assert!(G101Rt::new(&crate::options::G101Options::default()).is_high_entropy_string(value));
        let strict = G101Rt::new(&crate::options::G101Options {
            entropy_threshold: 1_000.0,
            per_char_threshold: 100.0,
            ..Default::default()
        });
        assert!(!strict.is_high_entropy_string(value));
    }

    #[test]
    fn threshold_score_matches_golangci_convert_to_score() {
        assert_eq!(threshold_score(""), Some(Score::Low));
        assert_eq!(threshold_score("low"), Some(Score::Low));
        assert_eq!(threshold_score("MEDIUM"), Some(Score::Medium));
        assert_eq!(threshold_score("high"), Some(Score::High));
        // Upstream returns -1 for anything else, which never filters.
        assert_eq!(threshold_score("bogus"), None);
    }

    #[test]
    fn issue_scores_match_upstream_metadata() {
        // G101 is High severity but only Low confidence, so `confidence: medium`
        // drops every hardcoded-credential finding.
        assert_eq!(issue_scores("G101", "G101: x"), (Score::High, Score::Low));
        assert_eq!(issue_scores("G112", "G112: x"), (Score::Medium, Score::Low));
        assert_eq!(issue_scores("G104", "G104: x"), (Score::Low, Score::High));
        // Unknown ids stay at Low/Low so a new rule is never filtered by default.
        assert_eq!(issue_scores("G999", "G999: x"), (Score::Low, Score::Low));
    }

    #[test]
    fn g402_confidence_depends_on_the_message() {
        assert_eq!(
            issue_scores("G402", "G402: TLS InsecureSkipVerify set to true."),
            (Score::High, Score::High)
        );
        assert_eq!(
            issue_scores("G402", "G402: TLS InsecureSkipVerify may be set to true."),
            (Score::High, Score::Low)
        );
    }

    #[test]
    fn parse_go_int_lit_handles_bases() {
        assert_eq!(parse_go_int_lit("0o777"), Some(0o777));
        assert_eq!(parse_go_int_lit("0755"), Some(0o755));
        assert_eq!(parse_go_int_lit("493"), Some(493));
        assert_eq!(parse_go_int_lit("0x100"), Some(256));
        assert_eq!(parse_go_int_lit("0b1010"), Some(10));
        assert_eq!(parse_go_int_lit("1_024"), Some(1024));
    }

    #[test]
    fn mode_subset_matches_upstream() {
        assert!(mode_is_subset(0o750, 0o750));
        assert!(mode_is_subset(0o700, 0o750));
        assert!(!mode_is_subset(0o755, 0o750));
        assert!(!mode_is_subset(0o644, 0o600));
        assert!(mode_is_subset(0o600, 0o600));
    }

    #[test]
    fn g303_tmp_pattern_matches_upstream() {
        let re = g303_tmp_pattern();
        assert!(re.is_match("/tmp"));
        assert!(re.is_match("/tmp/demo"));
        assert!(re.is_match("/var/tmp/x"));
        assert!(re.is_match("/usr/tmp/x"));
        assert!(!re.is_match("/var/lib/demo"));
        assert!(!re.is_match("/home/tmp"));
    }
}
