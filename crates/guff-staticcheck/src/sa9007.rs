//! SA9007 — deleting a directory that shouldn't be deleted.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa9007` (v0.8.2).

use std::sync::OnceLock;

use guff_analysis::callcheck::{flatten_ir_value, static_callee};
use guff_analysis::code::func_name_in_package;
use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RelatedInformation, RunError, RunFn,
};
use guff_ssa::function::Function;
use guff_ssa::ids::{FuncId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::value::Value;
use guff_types::signature::signature_recv;

use crate::irsource::Sources;

/// `irutil.CallName` of a call to a function of package os, without the
/// package.
fn os_call<'a>(ir: &'a BuildIrResult, call: &CallCommon) -> Option<&'a str> {
    if call.method.is_some() {
        return None;
    }
    let obj = ir.prog.functions.get(static_callee(call)?).object?;
    let name =
        func_name_in_package(&ir.prog.object_arena, &ir.prog.package_arena, obj, "os")?;
    let sig = obj.typ(&ir.prog.object_arena)?;
    signature_recv(&ir.prog.type_arena, sig).is_none().then_some(name)
}

fn is_remove_all(ir: &BuildIrResult, func: &Function, id: InstrId) -> bool {
    let call = match func.instrs.get(id) {
        InstrData::Call(c) => &c.call,
        InstrData::Defer(d) => &d.call,
        InstrData::Go(g) => &g.call,
        _ => return false,
    };
    os_call(ir, call) == Some("RemoveAll")
}

struct Deleted {
    func: FuncId,
    /// The call of `os.RemoveAll`.
    call: InstrId,
    /// Its argument: the call of `name`, or the first result of it.
    arg: Value,
    name: &'static str,
    kind: &'static str,
}

fn deleted(ir: &BuildIrResult, fid: FuncId, id: InstrId) -> Option<Deleted> {
    let view = ir.view(fid);
    let func = view.func(ir.prog.functions.get(fid));
    let arg = match func.instrs.get(id) {
        InstrData::Call(c) => c.call.args.first(),
        InstrData::Defer(d) => d.call.args.first(),
        InstrData::Go(g) => g.call.args.first(),
        _ => None,
    };
    let arg = view.resolve(flatten_ir_value(func, *arg?)?);
    let Value::Instr(aid) = arg else { return None };
    let (name, kind) = match func.instrs.get(aid) {
        InstrData::Call(c) => match os_call(ir, &c.call)? {
            "TempDir" => ("os.TempDir", "temporary"),
            _ => return None,
        },
        InstrData::Extract(e) if e.index == 0 => {
            let Value::Instr(tuple) = e.tuple else { return None };
            let InstrData::Call(c) = func.instrs.get(tuple) else { return None };
            match os_call(ir, &c.call)? {
                "UserCacheDir" => ("os.UserCacheDir", "cache"),
                "UserConfigDir" => ("os.UserConfigDir", "config"),
                "UserHomeDir" => ("os.UserHomeDir", "home"),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Deleted { func: fid, call: id, arg, name, kind })
}

/// What `name` returns on this machine; empty where it fails. Upstream calls
/// the function, on the machine that lints.
fn example(name: &str) -> String {
    example_from(name, std::env::consts::OS, &|key| std::env::var(key).unwrap_or_default())
}

fn example_from(name: &str, goos: &str, env: &dyn Fn(&str) -> String) -> String {
    let under = |key: &str, rest: &str| match env(key) {
        dir if dir.is_empty() => dir,
        dir => dir + rest,
    };
    // An `XDG_*` that is set has to be absolute, or the call fails.
    let xdg = |key: &str, fallback: &str| match env(key) {
        dir if dir.is_empty() => under("HOME", fallback),
        dir if dir.starts_with('/') => dir,
        _ => String::new(),
    };
    match (name, goos) {
        ("os.TempDir", "windows") => {
            let dir = std::env::temp_dir().to_string_lossy().into_owned();
            match dir.strip_suffix('\\') {
                Some(d) if !d.ends_with(':') => d.to_string(),
                _ => dir,
            }
        }
        ("os.TempDir", _) => match env("TMPDIR") {
            dir if dir.is_empty() => "/tmp".into(),
            dir => dir,
        },
        ("os.UserHomeDir", "windows") => env("USERPROFILE"),
        ("os.UserHomeDir", _) => env("HOME"),
        ("os.UserCacheDir", "windows") => env("LocalAppData"),
        ("os.UserCacheDir", "macos") => under("HOME", "/Library/Caches"),
        ("os.UserCacheDir", _) => xdg("XDG_CACHE_HOME", "/.cache"),
        ("os.UserConfigDir", "windows") => env("AppData"),
        ("os.UserConfigDir", "macos") => under("HOME", "/Library/Application Support"),
        ("os.UserConfigDir", _) => xdg("XDG_CONFIG_HOME", "/.config"),
        _ => String::new(),
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA9007 requires buildir analyzer".to_string())?;

    let mut found = Vec::new();
    for &fid in ir.ir_src_funcs() {
        let func = ir.prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &id in &block.instrs {
                if is_remove_all(ir, func, id) {
                    found.extend(deleted(ir, fid, id));
                }
            }
        }
    }
    if found.is_empty() {
        return Ok(None);
    }

    let mut pending = Vec::new();
    {
        let sources = Sources::new(pass);
        for Deleted { func: fid, call, arg, name, kind } in found {
            let orig = ir.prog.functions.get(fid);
            let view = ir.view(fid);
            let mut text = format!("this call to {name} returns the user's {kind} directory");
            let ex = example(name);
            if !ex.is_empty() {
                text.push_str(", for example ");
                text.push_str(&ex);
            }
            let related = sources
                .of_value(&ir.prog, orig, view.func(orig), arg, None)
                .map(|pos| RelatedInformation { pos, end: 0, message: text });
            pending.push(Diagnostic {
                pos: sources.start(orig.pos(call).0 as u32),
                message: format!(
                    "this call to os.RemoveAll deletes the user's entire {kind} directory, not a subdirectory therein"
                ),
                related: related.into_iter().collect(),
                ..Diagnostic::default()
            });
        }
    }
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

fn sa9007_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA9007",
        doc: "deleting a directory that shouldn't be deleted",
        url: "https://staticcheck.dev/docs/checks/#SA9007",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa9007_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa9007_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }

    #[test]
    fn example_follows_package_os() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |key: &str| {
                pairs.iter().find(|(k, _)| *k == key).map_or(String::new(), |(_, v)| (*v).into())
            }
        };
        let home = env(&[("HOME", "/h"), ("TMPDIR", "/t/")]);
        for (name, goos, want) in [
            // Go returns $TMPDIR as it is, trailing slash included.
            ("os.TempDir", "macos", "/t/"),
            ("os.UserHomeDir", "linux", "/h"),
            ("os.UserCacheDir", "macos", "/h/Library/Caches"),
            ("os.UserCacheDir", "linux", "/h/.cache"),
            ("os.UserConfigDir", "macos", "/h/Library/Application Support"),
            ("os.UserConfigDir", "linux", "/h/.config"),
        ] {
            assert_eq!(example_from(name, goos, &home), want, "{name} on {goos}");
        }
        let xdg = env(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/x"), ("XDG_CONFIG_HOME", "rel")]);
        assert_eq!(example_from("os.UserCacheDir", "linux", &xdg), "/x");
        assert_eq!(example_from("os.UserConfigDir", "linux", &xdg), "");
        let none = env(&[]);
        assert_eq!(example_from("os.TempDir", "linux", &none), "/tmp");
        for name in ["os.UserHomeDir", "os.UserCacheDir", "os.UserConfigDir"] {
            assert_eq!(example_from(name, "macos", &none), "", "{name}");
        }
    }
}
