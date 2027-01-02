//! The `buildir` analyzer — construct SSA/IR for dependent passes.
//!
//! Port of `honnef.co/go/tools/internal/passes/buildir`.

use std::collections::HashSet;
use std::collections::VecDeque;
use std::sync::OnceLock;

use std::sync::{Arc, Mutex};

use guff::ast::Expr;
use guff_ssa::ids::FuncId;
use guff_ssa::mode::BuilderMode;
use guff_ssa::program::Program;
use guff_ssa::ids::PackageId;
use guff_ssa::irview::IrView;
use guff_ssa::source::ExprValueIndex;
use guff_ssa::ssautil::build_package_for_analysis;
use guff_ssa::value::Value;
use guff_types::PackageId as TypePackageId;

use crate::analyzer::{AnalysisResult, Analyzer, RunError, RunFn};
use crate::pass::Pass;
use crate::passes::facts::ctrlflow;
use crate::passes::inspect;

/// SSA intermediate representation for the current package.
///
/// Port of `buildir.IR`.
#[derive(Clone)]
pub struct BuildIrResult {
    pub prog: Arc<Program>,
    pub pkg: PackageId,
    pub type_pkg: TypePackageId,
    pub src_funcs: Vec<FuncId>,
    /// Built on first use; only SA4006 / SA4031 resolve source expressions.
    expr_values: OnceLock<ExprValueIndex>,
    /// Built on first use — see [`Self::src_funcs_with_methods`].
    src_funcs_all: OnceLock<Vec<FuncId>>,
    /// See [`Self::ir_src_funcs`].
    ir_src_funcs: OnceLock<Vec<FuncId>>,
    /// Built on first use — see [`Self::expr_values_with_methods`].
    expr_values_all: OnceLock<ExprValueIndex>,
    /// Built on first use — see [`Self::call_sites`].
    call_sites: OnceLock<crate::callcheck::CallSites>,
    /// The views asked for last, newest at the end — see [`Self::view`].
    views: Arc<Mutex<VecDeque<(FuncId, Arc<IrView>)>>>,
    /// `GUFF_DEBUG_RSS` only: releases this program's bytes from the live
    /// SSA total when the last clone of the result is dropped.
    rss_live: Option<Arc<SsaLiveGuard>>,
}

/// `GUFF_DEBUG_RSS` bookkeeping: bytes of buildir SSA currently alive across
/// all packages, and the maximum it reached.
static SSA_LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SSA_LIVE_PEAK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct SsaLiveGuard(usize);

impl SsaLiveGuard {
    fn new(bytes: usize) -> Self {
        use std::sync::atomic::Ordering;
        let now = SSA_LIVE.fetch_add(bytes, Ordering::Relaxed) + bytes;
        SSA_LIVE_PEAK.fetch_max(now, Ordering::Relaxed);
        Self(bytes)
    }
}

impl Drop for SsaLiveGuard {
    fn drop(&mut self) {
        SSA_LIVE.fetch_sub(self.0, std::sync::atomic::Ordering::Relaxed);
    }
}

impl BuildIrResult {
    pub fn new(
        prog: Arc<Program>,
        pkg: PackageId,
        type_pkg: TypePackageId,
        src_funcs: Vec<FuncId>,
    ) -> Self {
        Self {
            prog,
            pkg,
            type_pkg,
            src_funcs,
            expr_values: OnceLock::new(),
            src_funcs_all: OnceLock::new(),
            ir_src_funcs: OnceLock::new(),
            expr_values_all: OnceLock::new(),
            call_sites: OnceLock::new(),
            views: Arc::default(),
            rss_live: None,
        }
    }

    /// `SrcFuncs` as go/ssa's `buildssa` and honnef's `buildir` define it: every
    /// named function declared in the package, **methods included**.
    ///
    /// [`Self::src_funcs`] honours the `buildir_src_methods` setting, which
    /// guff-lint turns off outside contextcheck runs — not for correctness but
    /// because SA5011 over-reports once method bodies are visible (guff-ssa is a
    /// go/ssa port and has no σ-nodes, so SA5011's value-identity test matches
    /// across branches where honnef's SSI form would not; see
    /// `docs/COMPAT-HARDENING.md` §7). A check that needs upstream's SrcFuncs
    /// and does not have that precision gap should use this instead.
    ///
    /// No SSA is rebuilt: `prog` already holds every function in the package,
    /// so this is a filter over the arena the pass already owns.
    pub fn src_funcs_with_methods(&self) -> &[FuncId] {
        self.src_funcs_all
            .get_or_init(|| collect_src_funcs_with_methods(&self.prog, self.pkg))
    }

    /// honnef's `buildir.IR.SrcFuncs`, which every staticcheck port walks:
    /// [`Self::src_funcs_with_methods`] and the package initializer with the
    /// literals written in it. `buildssa` collects declarations from the syntax
    /// and so never sees `var cmd = &cobra.Command{Run: func(…) {…}}` or a
    /// Ginkgo `var _ = Describe("…", func() {…})`; go/ir takes the list of
    /// functions it created.
    pub fn ir_src_funcs(&self) -> &[FuncId] {
        self.ir_src_funcs.get_or_init(|| {
            let mut funcs = self.src_funcs_with_methods().to_vec();
            if let Some(init) = self.prog.packages.get(self.pkg).init {
                funcs.push(init);
                collect_anon_funcs(&self.prog, init, &mut funcs);
            }
            funcs
        })
    }

    /// Expression → SSA value index over [`Self::src_funcs`]. Shared by every
    /// analyzer that runs on this package, since the runner hands them all the
    /// same `Arc<BuildIrResult>`.
    pub fn expr_values(&self) -> &ExprValueIndex {
        self.expr_values
            .get_or_init(|| ExprValueIndex::build(&self.prog, &self.src_funcs))
    }

    /// [`Self::expr_values`] over [`Self::ir_src_funcs`].
    ///
    /// `expr_values` inherits whatever `buildir_src_methods` left in
    /// `src_funcs`, and outside a contextcheck run that is members only — so an
    /// expression inside a method body resolves to nothing at all. For an
    /// analyzer that walks the AST and asks "what value is this expression?",
    /// that is not a cost knob, it is a blind spot the size of every method in
    /// the package: SA4006 reported `x := f(); x = g(); return x` in a function
    /// and stayed silent on the identical body with a receiver on it.
    ///
    /// This is the same escape hatch [`Self::src_funcs_with_methods`] is, one
    /// level up, and it exists for the same reason: the members-only default is
    /// there to keep **SA5011** from over-reporting (guff-ssa has no σ-nodes),
    /// and no other check should be paying for that.
    ///
    /// No SSA is rebuilt. The entries are a superset of `expr_values`', and the
    /// ones they share resolve to the same value: an expression belongs to
    /// exactly one function, so adding methods can only fill in answers that
    /// were previously absent.
    pub fn expr_values_with_methods(&self) -> &ExprValueIndex {
        self.expr_values_all
            .get_or_init(|| ExprValueIndex::build(&self.prog, self.ir_src_funcs()))
    }

    /// Every resolved static call site in [`Self::ir_src_funcs`],
    /// in walk order, with its rendered call-target name. Built once on first
    /// ask.
    ///
    /// Twenty-five staticcheck analyzers hand [`crate::callcheck::run`] a rule
    /// table keyed by call-target name. Each of them used to walk every
    /// instruction of every function, resolve the callee and look its name up
    /// — first to find out whether the package calls any of its rules at all
    /// (0.32s of self CPU on prometheus `./...`), and then, when it did (most
    /// packages call *something* `fmt.Sprintf`-shaped), once more to find the
    /// sites. The sites and their names are the same for all of them, so the
    /// first analyzer to ask resolves them and the others filter a flat list
    /// by name index (PERF_TASKS_V9 V9-29).
    ///
    /// `build` supplies the index — naming a target needs the type arenas and
    /// the call-target memo, which live above this pass. Same lifetime as the
    /// other lazy indices here: the runner hands every analyzer for a package
    /// the same `Arc<BuildIrResult>` and drops it when the last one is done.
    pub fn call_sites(
        &self,
        build: impl FnOnce() -> crate::callcheck::CallSites,
    ) -> &crate::callcheck::CallSites {
        self.call_sites.get_or_init(build)
    }

    /// Function `fid` as honnef's IR has it, for the checks that ask whether a
    /// value has a use. See [`guff_ssa::irview`].
    ///
    /// Only the last few are kept: a check asks about one function after the
    /// other, and a view can hold a copy of the body. Keeping all of them cost
    /// nats-server 5% more memory.
    pub fn view(&self, fid: FuncId) -> Arc<IrView> {
        const KEEP: usize = 8;
        let find = |views: &VecDeque<(FuncId, Arc<IrView>)>| {
            views.iter().rev().find(|(f, _)| *f == fid).map(|(_, v)| v.clone())
        };
        if let Some(v) = find(&self.views.lock().expect("views lock")) {
            return v;
        }
        let view = Arc::new(IrView::build(&self.prog, fid));
        let mut views = self.views.lock().expect("views lock");
        if views.len() == KEEP {
            views.pop_front();
        }
        views.push_back((fid, view.clone()));
        view
    }

    /// `fn.ValueForExpr(e)` in [`Self::view`] of the function that holds `e`,
    /// methods included.
    pub fn view_value(&self, e: &Expr) -> Option<(FuncId, Value)> {
        let ev = self.expr_values_with_methods().get(e)?;
        let view = self.view(ev.func);
        let v = if view.is_split() { view.value_for_expr(e)? } else { ev.value };
        Some((ev.func, view.resolve(v)))
    }

    /// Whether `ir.EnclosingFunction` finds `fid` for the syntax in it. It looks
    /// the declaration up among the package's members, which a function named
    /// `_` is not one of. From there it follows function literals only, so the
    /// body of a range-over-func loop — a function of its own — counts as the
    /// function around it, which knows nothing of the values inside, and a
    /// literal in such a body is not found at all.
    pub fn is_enclosing_func(&self, fid: FuncId) -> bool {
        let mut f = self.prog.functions.get(fid);
        loop {
            if f.is_range_yield() {
                return false;
            }
            match f.parent {
                Some(p) => f = self.prog.functions.get(p),
                None => return f.name != "_",
            }
        }
    }

    /// `fn.ValueForExpr(id)`, `isAddr` included, for an identifier by its node
    /// id. (See [`Self::view_value`].)
    pub fn view_ident(&self, id: u32) -> Option<(FuncId, Value, bool)> {
        let ev = self.expr_values_with_methods().get_id(id)?;
        let view = self.view(ev.func);
        let (v, is_addr) =
            if view.is_split() { view.value_for_id(id)? } else { (ev.value, ev.is_addr) };
        Some((ev.func, view.resolve(v), is_addr))
    }
}

// SSA results are immutable after construction. The type-checker arenas behind
// `Program` are not formally proven `Sync`, but analysis only reads them.
unsafe impl Send for BuildIrResult {}
unsafe impl Sync for BuildIrResult {}

fn collect_src_funcs(prog: &Program, pkg: PackageId, include_methods: bool) -> Vec<FuncId> {
    if include_methods {
        collect_src_funcs_with_methods(prog, pkg)
    } else {
        collect_src_funcs_members_only(prog, pkg)
    }
}

/// Package-level functions only (`Package.members`). Cheaper RSS/walk; enough
/// when no consumer needs method bodies in `SrcFuncs` (prometheus without
/// contextcheck).
fn collect_src_funcs_members_only(prog: &Program, pkg: PackageId) -> Vec<FuncId> {
    use guff_ssa::member::MemberData;

    let mut funcs = Vec::new();
    let ssa_pkg = prog.packages.get(pkg);
    // Sort by member name so FxHash map order cannot reorder analyzer walks
    // (PERF_TASKS_V2 §0-12 / §A-1).
    let mut top: Vec<(&str, FuncId)> = ssa_pkg
        .members
        .iter()
        .filter_map(|(name, m)| match m {
            MemberData::Function(fid) => Some((name.as_str(), *fid)),
            _ => None,
        })
        .collect();
    top.sort_by(|(a, _), (b, _)| a.cmp(b));
    for (_, fid) in top {
        funcs.push(fid);
        collect_anon_funcs(prog, fid, &mut funcs);
    }
    funcs
}

/// Match `golang.org/x/tools/go/analysis/passes/buildssa`: SrcFuncs is every
/// named function declared in the package's AST (package-level *and* methods).
/// Methods are absent from `Package.members`, so this is required for
/// contextcheck on receivers like `(*ReadyChecker).IsReady` (helm).
pub fn collect_src_funcs_with_methods(prog: &Program, pkg: PackageId) -> Vec<FuncId> {
    let mut seen = HashSet::new();
    let mut named: Vec<(String, FuncId)> = Vec::new();
    for (fid, f) in prog.functions.iter() {
        if f.pkg != Some(pkg) {
            continue;
        }
        if f.object.is_none() {
            continue;
        }
        if f.blocks.is_empty() {
            continue;
        }
        if matches!(
            f.synthetic.as_deref(),
            Some("from type information (on demand)" | "missing generic origin")
        ) {
            continue;
        }
        if !seen.insert(fid) {
            continue;
        }
        named.push((f.name.clone(), fid));
    }
    named.sort_by(|(a, _), (b, _)| a.cmp(b));

    let mut funcs = Vec::new();
    for (_, fid) in named {
        funcs.push(fid);
        collect_anon_funcs(prog, fid, &mut funcs);
    }
    funcs
}

fn collect_anon_funcs(prog: &Program, fid: FuncId, out: &mut Vec<FuncId>) {
    let anon = prog.functions.get(fid).anon_funcs.clone();
    for child in anon {
        out.push(child);
        collect_anon_funcs(prog, child, out);
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    // Still build SSA for ill-typed packages when requested (golangci / go/ssa
    // do the same for contextcheck on helm). Default skip keeps prometheus-sized
    // peak RSS down; guff-lint sets `buildir_despite_errors` when contextcheck
    // is enabled. Analyzer `run_despite_errors` stays true so the runner reaches
    // this gate instead of skipping the action entirely.
    if pass.pkg().ill_typed
        && !pass
            .settings::<bool>("buildir_despite_errors")
            .copied()
            .unwrap_or(false)
    {
        return Err("buildir: package is ill-typed".into());
    }
    let artifacts = pass
        .pkg()
        .type_artifacts
        .as_ref()
        .ok_or_else(|| "buildir requires type artifacts (load with types mode)".to_string())?
        .snapshot_for_ssa();
    let fset = pass.fset().clone();
    let timing = std::env::var_os("GUFF_DEBUG_CACHE").is_some();
    let t0 = timing.then(std::time::Instant::now);
    // GLOBAL_DEBUG emits DebugRefs needed by ValueForExpr (SA4006, SA4023,
    // SA4031, SA9008) and by `guff_ssa::irview` (those, SA4009, SA4010, SA4017
    // and SA9007).
    // When those checks are off, skip the extra IR — settings default to true
    // so unset bags (unit tests) stay conservative.
    let mut mode = if pass
        .settings::<bool>("buildir_global_debug")
        .copied()
        .unwrap_or(true)
    {
        BuilderMode::GLOBAL_DEBUG
    } else {
        BuilderMode::default()
    };
    // staticcheck builds honnef's IR, which fills a partial array literal in
    // place (SA4006 then never reports `ar = [3]int{g()}`). Of the go/ssa
    // linters that also read this IR, unusedwrite and unparam read those
    // functions from `LiftNotes::go_ssa_body`.
    // DEFERRED: nilness should too.
    mode |= BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS;
    if pass.settings::<bool>("buildir_go_ssa_body").copied().unwrap_or(true) {
        mode |= BuilderMode::KEEP_GO_SSA_BODY;
    }
    // honnef's IR evaluates every element of a composite literal before the
    // one store of its `CompositeValue`; x/tools v0.52's go/ssa interleaves
    // the element stores with their evaluation. This IR is staticcheck's.
    mode |= BuilderMode::IR_COMPLIT_STOREBUF;
    // honnef's IR (go/ir v0.8.2 `indexType`) folds a type parameter's index
    // modes with the max-returning `meet` that x/tools v0.53 replaced with
    // `min`. The go/ssa linters reading this IR cannot tell: every shape
    // that differs has a string or array term, so T is not nillable and
    // nilness holds no nil fact for the operand, and the only Alloc the min
    // form adds has a type-parameter element (not a struct or array, so
    // unusedwrite skips it).
    mode |= BuilderMode::IR_INDEX_MEET_MAX;
    // honnef's IR (go/ir v0.8.2 `builder.builtin`) folds `len`/`cap` to a
    // constant only when the core type of the dereferenced operand is an
    // array, as x/tools v0.52 did; v0.53's `arrayLen` also folds type sets
    // such as `~[N]E | ~*[N]E` that have no core type.
    mode |= BuilderMode::IR_LEN_CORE_TYPE;
    // go/ssa drops the statements after a call that cannot return, and every
    // linter downstream of `buildssa` sees the IR that way. `ctrlflow` is what
    // knows which calls those are. (Go: `buildssa`'s
    // `prog.SetNoReturn(cfgs.NoReturn)`.)
    let no_return = pass
        .result_of::<ctrlflow::CtrlFlowResult>(ctrlflow::analyzer())
        .map(|r| r.no_return_objects().clone())
        .unwrap_or_default();
    let go_version = crate::code::module_go_version(pass);
    let built = build_package_for_analysis(artifacts, pass.files(), fset, mode, no_return, &go_version)
        .map_err(|e| format!("buildir: {e}"))?;
    if let Some(t0) = t0 {
        let el = t0.elapsed().as_secs_f64();
        if el > 1.0 {
            eprintln!(
                "guff: buildir {} {:.2}s ({} files)",
                pass.pkg().pkg_path,
                el,
                pass.files().len(),
            );
        }
    }

    let rss_live = std::env::var_os("GUFF_DEBUG_RSS")
        .is_some()
        .then(|| Arc::new(sample_ssa_rss(pass.pkg().pkg_path.as_str(), &built.prog)));

    // Default true (go/ssa SrcFuncs includes methods) for direct analyzer use /
    // unit tests. guff-lint sets this false when contextcheck is off to avoid
    // ~70MiB peak RSS on large corpora that do not need method SrcFuncs.
    let include_methods = pass
        .settings::<bool>("buildir_src_methods")
        .copied()
        .unwrap_or(true);
    let src_funcs = collect_src_funcs(&built.prog, built.pkg, include_methods);
    let mut result = BuildIrResult::new(Arc::new(built.prog), built.pkg, built.type_pkg, src_funcs);
    result.rss_live = rss_live;
    Ok(Some(Box::new(result)))
}

/// SSA size sample (PERF_TASKS_V2 C-8, V9 §V9-7). Shared type-arena bases are
/// already counted in the post-typecheck report; here we charge the owned
/// overlays plus the SSA functions (by component, see [`guff_ssa::rss`]).
/// Returns the guard that keeps the bytes in the live total.
fn sample_ssa_rss(pkg_path: &str, prog: &Program) -> SsaLiveGuard {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Mutex;

    static SAMPLES: AtomicU64 = AtomicU64::new(0);
    static BIGGEST: AtomicUsize = AtomicUsize::new(0);
    static SUM: Mutex<guff_ssa::rss::SsaBytes> = Mutex::new(guff_ssa::rss::SsaBytes {
        functions: 0, blocks: 0, instrs: 0, instr_heap: 0, referrers: 0, reg_nums: 0,
        instr_pos: 0, objects: 0, other: 0, n_functions: 0, n_blocks: 0, n_instrs: 0,
    });

    let mut acct = guff_types::RetainedBytes::default();
    prog.type_arena.account_overlay_only(&mut acct);
    prog.object_arena.account_overlay_only(&mut acct);
    prog.package_arena.account_overlay_only(&mut acct);
    // ScopeArena is emptied in snapshot_for_ssa.
    let ssa = guff_ssa::rss::account_program(prog);
    let incr = acct.types_total().saturating_add(ssa.total());
    let n = SAMPLES.fetch_add(1, Ordering::Relaxed) + 1;
    let guard = SsaLiveGuard::new(incr);
    let sum = {
        let mut sum = SUM.lock().unwrap_or_else(|e| e.into_inner());
        sum.add(&ssa);
        *sum
    };
    let mib = |b: usize| b as f64 / (1024.0 * 1024.0);
    if incr > BIGGEST.fetch_max(incr, Ordering::Relaxed) {
        eprintln!(
            "guff:   ssa biggest pkg={pkg_path} {:.1}MiB (overlays {:.1} + ssa {:.1}: \
             {} funcs, {} blocks, {} instrs)",
            mib(incr),
            mib(acct.types_total()),
            mib(ssa.total()),
            ssa.n_functions,
            ssa.n_blocks,
            ssa.n_instrs,
        );
    }
    if n % 16 == 0 || n == 1 {
        eprintln!(
            "guff:   ssa live peak≈{:.1}MiB (now {:.1}) across {n} buildir pkgs; \
             summed ssa {:.1}MiB = funcs {:.1} blocks {:.1} instrs {:.1} instr-heap {:.1} \
             referrers {:.1} reg_nums {:.1} instr_pos {:.1} objects {:.1} other {:.1} \
             ({} funcs, {} blocks, {} instrs)",
            mib(SSA_LIVE_PEAK.load(Ordering::Relaxed)),
            mib(SSA_LIVE.load(Ordering::Relaxed)),
            mib(sum.total()),
            mib(sum.functions),
            mib(sum.blocks),
            mib(sum.instrs),
            mib(sum.instr_heap),
            mib(sum.referrers),
            mib(sum.reg_nums),
            mib(sum.instr_pos),
            mib(sum.objects),
            mib(sum.other),
            sum.n_functions,
            sum.n_blocks,
            sum.n_instrs,
        );
    }
    guard
}

fn buildir_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "buildir",
        doc: "build SSA IR for later passes",
        url: "https://staticcheck.dev/docs/checks/",
        run: run as RunFn,
        // Allow the runner to invoke buildir on ill-typed packages; the run()
        // body then honors `buildir_despite_errors` (set by guff-lint when
        // contextcheck is enabled). Without this, helm's ill-typed pkgs are
        // skipped before contextcheck can see SSA.
        run_despite_errors: true,
        requires: vec![inspect::analyzer(), ctrlflow::analyzer()],
        fact_types: vec![],
    }
}

/// The `buildir` analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(buildir_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use guff_packages::{typecheck_package, LoadMode, Package, TypecheckEnv};
    use guff_types::default_sizes;
    use guff::position::FileSet;

    use super::*;
    use crate::pass::PassInput;
    use crate::Pass;

    fn typechecked_package() -> Package {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../guff-packages/tests/testdata/typecheck/valid");
        let mut pkg = Package {
            id: "example.com/valid".into(),
            pkg_path: "example.com/valid".into(),
            dir: dir.clone(),
            compiled_go_files: vec![dir.join("main.go")],
            ..Package::default()
        };
        let fset = FileSet::new();
        // Let inference pick the driver's hasher rather than naming it here.
        let export_paths = Default::default();
        let dep_graph = Default::default();
        typecheck_package(
            &mut pkg,
            &fset,
            &export_paths,
            &dep_graph,
            default_sizes(),
            &TypecheckEnv::default(),
            LoadMode::LOAD_SYNTAX,
        );
        pkg
    }

    #[test]
    fn buildir_validates() {
        assert!(crate::validate::validate(&[analyzer()]).is_ok());
    }

    #[test]
    fn buildir_produces_src_funcs() {
        let pkg = typechecked_package();
        assert!(!pkg.ill_typed, "{:?}", pkg.errors);
        let fset = pkg.fset.clone().expect("fset");
        let mut diags = Vec::new();
        let mut facts = crate::facts::FactStore::default();
        let mut pass = PassInput {
            analyzer: analyzer(),
            fset: &fset,
            files: &pkg.syntax,
            pkg: &pkg,
            pkg_arc: None,
            types_info: pkg.types_info.as_deref(),
            types_sizes: default_sizes(),
            diagnostics: &mut diags,
            result_of: std::collections::HashMap::new(),
            facts: &mut facts,
            settings: std::sync::Arc::new(crate::SettingsBag::default()),
        }
        .build();

        let result = run(&mut pass).expect("buildir run");
        let ir = result
            .unwrap()
            .downcast::<BuildIrResult>()
            .expect("BuildIrResult");
        assert!(
            ir.src_funcs.iter().any(|fid| ir.prog.functions.get(*fid).name == "main"),
            "expected main in src_funcs, got {:?}",
            ir.src_funcs
                .iter()
                .map(|fid| ir.prog.functions.get(*fid).name.as_str())
                .collect::<Vec<_>>()
        );
    }
}
