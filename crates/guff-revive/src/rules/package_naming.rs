//! `package-naming` — enforce package naming conventions.
//!
//! Port of revive v1.17.1 `rule/package_naming.go`.

use std::path::Path;

use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::config;
use crate::failure::Failure;
use crate::settings::RuleArgument;
use crate::util::{go_regex, GoRegex};

const BAD_NAMES: &[&str] = &[
    "common", "interface", "interfaces", "misc", "type", "types", "util", "utils",
];

const EXTRA_BAD_NAMES: &[&str] = &[
    "api", "helpers", "miscellaneous", "models", "shared", "utilities",
];

const COMMON_STD: &[(&str, &str)] = &[
    ("bytes", "bytes"),
    ("bufio", "bufio"),
    ("flag", "flag"),
    ("context", "context"),
    ("errors", "errors"),
    ("filepath", "path/filepath"),
    ("fmt", "fmt"),
    ("http", "net/http"),
    ("io", "io"),
    ("ioutil", "io/ioutil"),
    ("json", "encoding/json"),
    ("log", "log"),
    ("math", "math"),
    ("net", "net"),
    ("os", "os"),
    ("strconv", "strconv"),
    ("reflect", "reflect"),
    ("regexp", "regexp"),
    ("runtime", "runtime"),
    ("sort", "sort"),
    ("strings", "strings"),
    ("sync", "sync"),
    ("time", "time"),
    ("url", "net/url"),
];

/// `Configure`.
#[derive(Default)]
struct Options {
    skip_convention: bool,
    convention: Option<GoRegex>,
    skip_top_level: bool,
    skip_default_bad: bool,
    check_extra_bad: bool,
    user_bad: Vec<String>,
    skip_common_std: bool,
    check_all_std: bool,
}

impl Options {
    fn new(pass: &Pass<'_>) -> Self {
        let mut o = Self::default();
        let args = config::rule_arguments(pass, "package-naming");
        let Some(RuleArgument::Map(map)) = args.first() else {
            return o;
        };
        for (key, value) in map {
            let is = |want: &str| config::is_rule_option(key, want);
            let yes = matches!(value, RuleArgument::String(s) if s == "true");
            if is("skipConventionNameCheck") {
                o.skip_convention = yes;
            } else if is("conventionNameCheckRegex") {
                if let RuleArgument::String(s) = value {
                    o.convention = go_regex(s);
                }
            } else if is("skipTopLevelCheck") {
                o.skip_top_level = yes;
            } else if is("skipDefaultBadNameCheck") {
                o.skip_default_bad = yes;
            } else if is("checkExtraBadName") {
                o.check_extra_bad = yes;
            } else if is("userDefinedBadNames") {
                if let RuleArgument::List(names) = value {
                    o.user_bad = names
                        .iter()
                        .filter_map(|n| match n {
                            RuleArgument::String(s) => Some(s.to_lowercase()),
                            _ => None,
                        })
                        .collect();
                }
            } else if is("skipCollisionWithCommonStd") {
                o.skip_common_std = yes;
            } else if is("checkCollisionWithAllStd") {
                o.check_all_std = yes;
            }
        }
        o
    }
}

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    options: Options,
    /// `alreadyCheckedNames`: one file per directory, which is one per package.
    checked: bool,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            options: Options::new(pass),
            checked: false,
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::File(file) = n else {
            return;
        };
        if self.checked {
            return;
        }
        let Some(name) = self
            .pass
            .fset()
            .file(file.pos())
            .map(|f| f.name().to_string())
        else {
            return;
        };
        self.checked = true;
        let dir = Path::new(&name)
            .parent()
            .and_then(|d| d.file_name())
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(message) = self.options.check(&file.name.name, &dir) {
            self.failures.push(Failure {
                rule: "package-naming",
                pos: file.name.name_pos.0 as u32,
                message,
                ..Failure::default()
            });
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}

impl Options {
    /// The failure for package `name` in a directory whose base name is `dir`.
    fn check(&self, name: &str, dir: &str) -> Option<String> {
        let without_test = name.strip_suffix("_test").unwrap_or(name);
        if let Some(re) = &self.convention {
            if !re.is_match(without_test) {
                return Some(format!(
                    "package name {name:?} doesn't match the convention defined by conventionNameCheckRegex"
                ));
            }
        } else if !self.skip_convention {
            if without_test.contains('_') {
                return Some(format!(
                    "don't use package name {name:?} that contains an underscore"
                ));
            }
            if without_test.chars().any(|c| c.is_ascii_uppercase()) {
                return Some(format!("don't use package name {name:?} that contains MixedCaps"));
            }
        }

        // Only the convention checks above look past the `_test` suffix; upstream
        // lowercases the *full* name for the lookups below, so an external test
        // package `util_test` is not the bad name `util`.
        let lower = name.to_lowercase();
        let lower = lower.as_str();
        if !self.skip_top_level && lower == "pkg" && dir != name {
            return Some(format!("don't use {name:?} as a root level package name"));
        }
        if !self.skip_default_bad && BAD_NAMES.contains(&lower) {
            return Some(format!(
                "don't use {name:?} because it is a bad package name according to https://go.dev/blog/package-names#bad-package-names"
            ));
        }
        if self.check_extra_bad && EXTRA_BAD_NAMES.contains(&lower) {
            return Some(format!(
                "don't use {name:?} because it is a bad package name (extra)"
            ));
        }
        if self.user_bad.iter().any(|n| n == lower) {
            return Some(format!(
                "don't use {name:?} because it is a bad package name (user-defined)"
            ));
        }
        let find = |table: &[(&str, &'static str)]| {
            table.iter().find(|(n, _)| *n == lower).map(|(_, path)| *path)
        };
        if self.check_all_std {
            find(ALL_STD).map(|path| {
                format!("don't use {name:?} because it conflicts with Go standard library package {path:?}")
            })
        } else if !self.skip_common_std {
            find(COMMON_STD).map(|path| {
                format!("don't use {name:?} because it conflicts with common Go standard library package {path:?}")
            })
        } else {
            None
        }
    }
}

/// `allStdNames`: package name → the first import path, by byte order, of the
/// standard library packages (go1.27.5) outside `internal` and `vendor`.
/// Upstream loads the list from the Go it runs under.
#[rustfmt::skip]
const ALL_STD: &[(&str, &str)] = &[
    ("adler32", "hash/adler32"),
    ("aes", "crypto/aes"),
    ("ascii85", "encoding/ascii85"),
    ("asn1", "encoding/asn1"),
    ("ast", "go/ast"),
    ("atomic", "sync/atomic"),
    ("base32", "encoding/base32"),
    ("base64", "encoding/base64"),
    ("big", "math/big"),
    ("binary", "encoding/binary"),
    ("bits", "math/bits"),
    ("bufio", "bufio"),
    ("build", "go/build"),
    ("buildinfo", "debug/buildinfo"),
    ("bytes", "bytes"),
    ("bzip2", "compress/bzip2"),
    ("cgi", "net/http/cgi"),
    ("cgo", "runtime/cgo"),
    ("cipher", "crypto/cipher"),
    ("cmp", "cmp"),
    ("cmplx", "math/cmplx"),
    ("color", "image/color"),
    ("comment", "go/doc/comment"),
    ("constant", "go/constant"),
    ("constraint", "go/build/constraint"),
    ("context", "context"),
    ("cookiejar", "net/http/cookiejar"),
    ("coverage", "runtime/coverage"),
    ("crc32", "hash/crc32"),
    ("crc64", "hash/crc64"),
    ("crypto", "crypto"),
    ("cryptotest", "testing/cryptotest"),
    ("csv", "encoding/csv"),
    ("debug", "runtime/debug"),
    ("des", "crypto/des"),
    ("doc", "go/doc"),
    ("draw", "image/draw"),
    ("driver", "database/sql/driver"),
    ("dsa", "crypto/dsa"),
    ("dwarf", "debug/dwarf"),
    ("ecdh", "crypto/ecdh"),
    ("ecdsa", "crypto/ecdsa"),
    ("ed25519", "crypto/ed25519"),
    ("elf", "debug/elf"),
    ("elliptic", "crypto/elliptic"),
    ("embed", "embed"),
    ("encoding", "encoding"),
    ("errors", "errors"),
    ("exec", "os/exec"),
    ("expvar", "expvar"),
    ("fcgi", "net/http/fcgi"),
    ("filepath", "path/filepath"),
    ("fips140", "crypto/fips140"),
    ("flag", "flag"),
    ("flate", "compress/flate"),
    ("fmt", "fmt"),
    ("fnv", "hash/fnv"),
    ("format", "go/format"),
    ("fs", "io/fs"),
    ("fstest", "testing/fstest"),
    ("gif", "image/gif"),
    ("gob", "encoding/gob"),
    ("gosym", "debug/gosym"),
    ("gzip", "compress/gzip"),
    ("hash", "hash"),
    ("heap", "container/heap"),
    ("hex", "encoding/hex"),
    ("hkdf", "crypto/hkdf"),
    ("hmac", "crypto/hmac"),
    ("hpke", "crypto/hpke"),
    ("html", "html"),
    ("http", "net/http"),
    ("httptest", "net/http/httptest"),
    ("httptrace", "net/http/httptrace"),
    ("httputil", "net/http/httputil"),
    ("image", "image"),
    ("importer", "go/importer"),
    ("io", "io"),
    ("iotest", "testing/iotest"),
    ("ioutil", "io/ioutil"),
    ("iter", "iter"),
    ("jpeg", "image/jpeg"),
    ("json", "encoding/json"),
    ("jsonrpc", "net/rpc/jsonrpc"),
    ("jsontext", "encoding/json/jsontext"),
    ("list", "container/list"),
    ("log", "log"),
    ("lzw", "compress/lzw"),
    ("macho", "debug/macho"),
    ("mail", "net/mail"),
    ("maphash", "hash/maphash"),
    ("maps", "maps"),
    ("math", "math"),
    ("md5", "crypto/md5"),
    ("metrics", "runtime/metrics"),
    ("mime", "mime"),
    ("mldsa", "crypto/mldsa"),
    ("mlkem", "crypto/mlkem"),
    ("mlkemtest", "crypto/mlkem/mlkemtest"),
    ("multipart", "mime/multipart"),
    ("net", "net"),
    ("netip", "net/netip"),
    ("os", "os"),
    ("palette", "image/color/palette"),
    ("parse", "text/template/parse"),
    ("parser", "go/parser"),
    ("path", "path"),
    ("pbkdf2", "crypto/pbkdf2"),
    ("pe", "debug/pe"),
    ("pem", "encoding/pem"),
    ("pkix", "crypto/x509/pkix"),
    ("plan9obj", "debug/plan9obj"),
    ("plugin", "plugin"),
    ("png", "image/png"),
    ("pprof", "net/http/pprof"),
    ("printer", "go/printer"),
    ("quick", "testing/quick"),
    ("quotedprintable", "mime/quotedprintable"),
    ("race", "runtime/race"),
    ("rand", "crypto/rand"),
    ("rc4", "crypto/rc4"),
    ("reflect", "reflect"),
    ("regexp", "regexp"),
    ("ring", "container/ring"),
    ("rpc", "net/rpc"),
    ("rsa", "crypto/rsa"),
    ("runtime", "runtime"),
    ("scanner", "go/scanner"),
    ("sha1", "crypto/sha1"),
    ("sha256", "crypto/sha256"),
    ("sha3", "crypto/sha3"),
    ("sha512", "crypto/sha512"),
    ("signal", "os/signal"),
    ("slices", "slices"),
    ("slog", "log/slog"),
    ("slogtest", "testing/slogtest"),
    ("smtp", "net/smtp"),
    ("sort", "sort"),
    ("sql", "database/sql"),
    ("strconv", "strconv"),
    ("strings", "strings"),
    ("structs", "structs"),
    ("subtle", "crypto/subtle"),
    ("suffixarray", "index/suffixarray"),
    ("sync", "sync"),
    ("synctest", "testing/synctest"),
    ("syntax", "regexp/syntax"),
    ("syscall", "syscall"),
    ("syslog", "log/syslog"),
    ("tabwriter", "text/tabwriter"),
    ("tar", "archive/tar"),
    ("template", "html/template"),
    ("testing", "testing"),
    ("textproto", "net/textproto"),
    ("time", "time"),
    ("tls", "crypto/tls"),
    ("token", "go/token"),
    ("trace", "runtime/trace"),
    ("types", "go/types"),
    ("tzdata", "time/tzdata"),
    ("unicode", "unicode"),
    ("unique", "unique"),
    ("unsafe", "unsafe"),
    ("url", "net/url"),
    ("user", "os/user"),
    ("utf16", "unicode/utf16"),
    ("utf8", "unicode/utf8"),
    ("uuid", "uuid"),
    ("version", "go/version"),
    ("weak", "weak"),
    ("x509", "crypto/x509"),
    ("xml", "encoding/xml"),
    ("zip", "archive/zip"),
    ("zlib", "compress/zlib"),
];
