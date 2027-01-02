//! Action graph construction and execution.
//!
//! Port of `golang.org/x/tools/go/analysis/checker` (`Action`, `Analyze`).

use crate::hash::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use guff::position::FileSet;
use guff_analysis::{
    ensure_builtin_fact_decoders, inherit_facts_into, outgoing_facts, validate, AnalysisResult,
    Analyzer, Diagnostic, FactStore, PassInput, SettingsBag, ValidateError, WireFact,
};
use guff_packages::Package;
use guff_types::default_sizes;

use crate::cache::{HashMode, IssueCache};

/// One unit of analysis work: one analyzer applied to one package.
///
/// Equivalent to `checker.Action`.
pub struct Action {
    pub analyzer: &'static Analyzer,
    pub package: Arc<Package>,
    pub is_root: std::sync::atomic::AtomicBool,
    pub deps: Vec<Arc<Action>>,
    settings: Arc<SettingsBag>,
    /// Optional persistent issues/facts cache (R24).
    cache: Option<Arc<IssueCache>>,
    state: Mutex<ActionState>,
}

#[derive(Default)]
struct ActionState {
    /// Shared behind an `Arc` so dependents read the producer's result by cloning
    /// the pointer, not deep-cloning the contents. `buildir`'s result owns a clone
    /// of the full type arena; the old per-dependent `clone_result` deep-copied it
    /// once per consuming analyzer *under the state lock*, which serialized the
    /// wave's workers and burned ~23s of extra user CPU on the Prometheus `./...`
    /// run (parallel was slower than sequential). Sharing the `Arc` removes both
    /// the copies and the contention, and keeps only one arena copy resident.
    result: Option<Arc<AnalysisResult>>,
    error: Option<String>,
    diagnostics: Vec<Diagnostic>,
    /// What importers inherit: the facts this action exports and the inherited
    /// ones that travel on, named by paths instead of arena ids. Let go
    /// once the last importer has run ([`release_finished_deps`]); with a cache
    /// the list lives until [`IssueCache::flush_facts`]. Behind an `Arc`
    /// so that importers read it without holding this action's lock.
    outgoing_facts: Arc<Vec<Arc<WireFact>>>,
}

/// Debug-only per-analyzer wall-time + action-count accumulator, printed when
/// `GUFF_DEBUG_CACHE` is set. Times sum across worker threads so the total can
/// exceed wall-clock; the point is the *relative* cost and the action count
/// (which reveals fact-producing analyzers fanning out over dependencies).
static ANALYZER_TIMING: std::sync::LazyLock<Mutex<HashMap<&'static str, (u128, usize)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::default()));

/// Debug-only per-analyzer share of [`InspectResult::preorder`] time
/// (PERF_TASKS_V2 B-0). Keyed by analyzer name; value is
/// `(nanos, nodes scanned, nodes delivered)`.
///
/// Filled by diffing the calling thread's preorder counters across one action —
/// valid because an action runs to completion on the thread that started it.
///
/// `scanned` vs `delivered` is how B-1c progress is read: an analyzer still on
/// the unmasked API has the two equal, a migrated one delivers only the kinds
/// it asked for.
static PREORDER_BY_ANALYZER: std::sync::LazyLock<Mutex<HashMap<&'static str, (u64, u64, u64)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::default()));

/// Debug-only per-package analyze accumulator, printed at `GUFF_DEBUG_CACHE=2`.
///
/// The per-analyzer table above sums CPU across workers, which answers "what is
/// expensive" but not "what is the run waiting on". Two sessions in a row cut
/// analyze CPU and moved wall by ~1% (gocritic memoization, the inspect kind
/// index), because the workers are only busy ~40% of the wall — so the number
/// that decides wall is the **critical path**, and its analyze half is the
/// slowest single package. This records both halves of that: summed CPU per
/// package, and the span from the package's first action starting to its last
/// finishing (which includes time the package spent blocked on a dependency).
static PACKAGE_TIMING: std::sync::LazyLock<Mutex<HashMap<String, PkgTiming>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::default()));

/// Debug-only `(package, analyzer) -> timing`, printed at `GUFF_DEBUG_CACHE=2`
/// for the package the analyze phase ends on.
///
/// The per-package table says *which* package the run waits for; this says what
/// that package spends its time in. Without it the tail package is a single
/// number and the only available move is to cut CPU everywhere — which is
/// exactly what moved wall by ~1% twice.
///
/// Each entry carries the same shape as [`PkgTiming`] — CPU *and* span — for the
/// same reason the per-package table does: the tail package's CPU exceeds its
/// span (its analyzers run in parallel), so the biggest CPU consumer is not
/// necessarily the one the package's span ends on. Cutting the former shrinks
/// CPU; only cutting the latter can shorten the phase.
static ANALYZER_BY_PACKAGE: std::sync::LazyLock<Mutex<HashMap<(String, &'static str), PkgTiming>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::default()));

/// Wall-clock origin for the span offsets in [`PkgTiming`]; first touched by
/// the first action to finish, i.e. the start of the analyze phase.
static ANALYZE_EPOCH: std::sync::LazyLock<std::time::Instant> =
    std::sync::LazyLock::new(std::time::Instant::now);

#[derive(Default, Clone, Copy)]
struct PkgTiming {
    /// Summed action time (across workers; can exceed the span).
    cpu_nanos: u128,
    actions: usize,
    /// Offsets from [`ANALYZE_EPOCH`], in nanoseconds.
    first_start: u128,
    last_end: u128,
}

impl PkgTiming {
    /// Fold one finished action in: CPU adds up, the span widens to cover it.
    fn merge(&mut self, nanos: u128, first_start: u128, last_end: u128) {
        self.cpu_nanos += nanos;
        self.actions += 1;
        if self.actions == 1 {
            self.first_start = first_start;
        } else {
            self.first_start = self.first_start.min(first_start);
        }
        self.last_end = self.last_end.max(last_end);
    }
}

/// `GUFF_DEBUG_CACHE` level, read once: `Action::execute` asks per action, and
/// `getenv` takes the process-wide env lock and scans `environ` linearly
/// (0.8% of CPU on prometheus `./...` before this was cached — PERF_TASKS_V9 §V9-48).
static TIMING_LEVEL: std::sync::LazyLock<u8> =
    std::sync::LazyLock::new(|| match std::env::var_os("GUFF_DEBUG_CACHE") {
        None => 0,
        Some(v) => v
            .to_str()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(1)
            .max(1),
    });

fn timing_enabled() -> bool {
    *TIMING_LEVEL >= 1
}

/// Whether the level-2 breakdown is on. Mirrors `guff-lint`'s `debug::detailed`;
/// the crates deliberately share no support crate, so keep the mapping in sync.
fn timing_detailed() -> bool {
    *TIMING_LEVEL >= 2
}

fn record_package_time(
    pkg_path: &str,
    analyzer: &'static str,
    start: std::time::Instant,
    nanos: u128,
) {
    let epoch = *ANALYZE_EPOCH;
    let first_start = start.saturating_duration_since(epoch).as_nanos();
    let last_end = first_start + nanos;
    if timing_detailed() {
        let mut m = ANALYZER_BY_PACKAGE.lock().unwrap_or_else(|e| e.into_inner());
        let entry = m.entry((pkg_path.to_string(), analyzer)).or_default();
        entry.merge(nanos, first_start, last_end);
    }
    let mut m = PACKAGE_TIMING.lock().unwrap_or_else(|e| e.into_inner());
    let entry = m.entry(pkg_path.to_string()).or_default();
    entry.merge(nanos, first_start, last_end);
}

/// Print and reset the per-package table: the slowest packages by CPU, and the
/// one whose span ends last (the tail the analyze phase cannot finish before).
fn report_package_timing() {
    if !timing_detailed() {
        return;
    }
    let mut m = PACKAGE_TIMING.lock().unwrap_or_else(|e| e.into_inner());
    if m.is_empty() {
        return;
    }
    let mut rows: Vec<(String, PkgTiming)> = m.drain().collect();
    drop(m);
    // Reset the companion table too, so a second run in the same process (the
    // watch mode) does not accumulate.
    let mut abp = ANALYZER_BY_PACKAGE.lock().unwrap_or_else(|e| e.into_inner());
    let by_pkg: HashMap<(String, &'static str), PkgTiming> = abp.drain().collect();
    drop(abp);

    let total_cpu: u128 = rows.iter().map(|(_, t)| t.cpu_nanos).sum();
    let span_end = rows.iter().map(|(_, t)| t.last_end).max().unwrap_or(0);
    rows.sort_by_key(|(_, t)| std::cmp::Reverse(t.cpu_nanos));

    eprintln!(
        "guff: per-package analyze time (top 20 of {} pkgs; {:.2}s total CPU, \
         {:.2}s from first action to last):",
        rows.len(),
        total_cpu as f64 / 1e9,
        span_end as f64 / 1e9,
    );
    for (path, t) in rows.iter().take(20) {
        eprintln!(
            "  {:>9.2}s CPU  {:>6} actions  [{:>6.2}s..{:>6.2}s]  {}",
            t.cpu_nanos as f64 / 1e9,
            t.actions,
            t.first_start as f64 / 1e9,
            t.last_end as f64 / 1e9,
            path,
        );
    }
    // The package the phase ends on — not necessarily the most expensive one,
    // which is the whole point of printing it separately.
    if let Some((path, t)) = rows.iter().max_by_key(|(_, t)| t.last_end) {
        eprintln!(
            "  tail: {} ends at {:.2}s ({:.2}s CPU over {:.2}s span)",
            path,
            t.last_end as f64 / 1e9,
            t.cpu_nanos as f64 / 1e9,
            (t.last_end - t.first_start) as f64 / 1e9,
        );
        report_analyzers_in_package(&by_pkg, path, *t);
    }
}

/// Print what the tail package spends its CPU on, and what its *span* ends on.
/// This is the number to act on: the phase cannot end before this package does,
/// and the package cannot finish faster than its own analyzer DAG.
///
/// Two orderings, because they answer different questions and the answers
/// differ. By CPU: what the package's work is made of — cut it and the machine
/// does less. By end offset: what the package is still waiting for when it
/// finishes — cut *that* and the phase gets shorter. A 20%-of-CPU analyzer that
/// finished at 40% of the span is free to delete and will not move wall at all.
fn report_analyzers_in_package(
    by_pkg: &HashMap<(String, &'static str), PkgTiming>,
    pkg_path: &str,
    pkg: PkgTiming,
) {
    let mut rows: Vec<(&'static str, PkgTiming)> = by_pkg
        .iter()
        .filter(|((p, _), _)| p == pkg_path)
        .map(|((_, a), t)| (*a, *t))
        .collect();
    if rows.is_empty() {
        return;
    }
    let secs = |n: u128| n as f64 / 1e9;
    let share = |n: u128| {
        if pkg.cpu_nanos > 0 {
            n as f64 / pkg.cpu_nanos as f64 * 100.0
        } else {
            0.0
        }
    };

    rows.sort_by_key(|(_, t)| std::cmp::Reverse(t.cpu_nanos));
    eprintln!(
        "  tail breakdown (top 15 of {} analyzers in that package, by CPU; \
         [start..end] are offsets into the analyze phase):",
        rows.len(),
    );
    for (name, t) in rows.iter().take(15) {
        eprintln!(
            "    {:>30} {:>8.3}s  {:>5.1}%  [{:>6.2}s..{:>6.2}s]",
            name,
            secs(t.cpu_nanos),
            share(t.cpu_nanos),
            secs(t.first_start),
            secs(t.last_end),
        );
    }

    // The critical tail *within* the tail package: the analyzers still running
    // when it finishes. Sorted by end offset so the last line is the one the
    // package's span actually ends on.
    //
    // `waited` — the gap between the package's first action and this analyzer's
    // first — separates the two reasons an analyzer can end last. Large CPU and
    // small `waited` means it is slow: make it cheaper. Small CPU and large
    // `waited` means it barely ran and simply started late, so making it cheaper
    // cannot help.
    //
    // `waited` does not say *why* it started late: its dependencies may still
    // have been running, or they may have finished long before and the workers
    // were busy elsewhere. Check the analyzer's `requires` and read each
    // dependency's own `[start..end]` above to tell those apart. On Prometheus's
    // tsdb, SA4006 / SA4010 / SA9005 require only `buildir` (and `inspect`),
    // `buildir` ended at 0.34s, and all three still start past 0.81s — for those
    // three it is ordering, not the DAG.
    rows.sort_by_key(|(_, t)| t.last_end);
    eprintln!("  tail critical path (last 5 analyzers to finish in that package):");
    for (name, t) in rows.iter().rev().take(5).rev() {
        eprintln!(
            "    {:>30} [{:>6.2}s..{:>6.2}s]  {:>8.3}s CPU ({:>5.1}%)  waited {:>6.2}s",
            name,
            secs(t.first_start),
            secs(t.last_end),
            secs(t.cpu_nanos),
            share(t.cpu_nanos),
            secs(t.first_start.saturating_sub(pkg.first_start)),
        );
    }
}

fn record_analyzer_time(name: &'static str, nanos: u128) {
    let mut m = ANALYZER_TIMING.lock().unwrap_or_else(|e| e.into_inner());
    let entry = m.entry(name).or_insert((0, 0));
    entry.0 += nanos;
    entry.1 += 1;
}

fn record_preorder_share(name: &'static str, nanos: u64, nodes: u64, hits: u64) {
    if nanos == 0 && nodes == 0 {
        return;
    }
    let mut m = PREORDER_BY_ANALYZER.lock().unwrap_or_else(|e| e.into_inner());
    let entry = m.entry(name).or_insert((0, 0, 0));
    entry.0 += nanos;
    entry.1 += nodes;
    entry.2 += hits;
}

/// Print and reset the per-analyzer timing table (top entries by total time).
pub(crate) fn report_analyzer_timing() {
    if !timing_enabled() {
        return;
    }
    let mut m = ANALYZER_TIMING.lock().unwrap_or_else(|e| e.into_inner());
    if m.is_empty() {
        return;
    }
    let mut rows: Vec<(&'static str, u128, usize)> =
        m.iter().map(|(k, (t, c))| (*k, *t, *c)).collect();
    rows.sort_by_key(|(_, t, _)| std::cmp::Reverse(*t));
    let analyze_total: u128 = rows.iter().map(|(_, t, _)| *t).sum();
    eprintln!("guff: per-analyzer analyze time (summed across workers, top 20):");
    for (name, nanos, count) in rows.iter().take(20) {
        eprintln!(
            "  {:>30} {:>9.2}s  {:>6} actions",
            name,
            *nanos as f64 / 1e9,
            count,
        );
    }
    m.clear();
    drop(m);
    report_preorder_timing(analyze_total);
    report_package_timing();
}

/// Print the B-0 measurement: how much of the analyze phase is spent inside
/// `InspectResult::preorder` re-walking ASTs.
///
/// `analyze_total` is the summed per-analyzer CPU from the table above, so the
/// share is apples-to-apples (both are summed across workers, not wall).
fn report_preorder_timing(analyze_total: u128) {
    if !guff_analysis::preorder_stats_enabled() {
        return;
    }
    let (calls, nodes, nanos, hits) = guff_analysis::preorder_totals();
    if calls == 0 {
        return;
    }
    let share = if analyze_total > 0 {
        nanos as f64 / analyze_total as f64 * 100.0
    } else {
        0.0
    };
    eprintln!(
        "guff: inspect preorder: {calls} calls, {nodes} nodes scanned, \
         {hits} delivered ({:.0}% filtered by mask{}), \
         {:.2}s total CPU ({share:.1}% of analyze CPU)",
        if nodes > 0 {
            (1.0 - hits as f64 / nodes as f64) * 100.0
        } else {
            0.0
        },
        if guff_analysis::masks_enabled() {
            ""
        } else {
            "; DISABLED via GUFF_INSPECT_MASKS=0"
        },
        nanos as f64 / 1e9,
    );
    // How much of that CPU is the traversal itself (PERF_TASKS_V8 §V8-4).
    // `nanos` above times `visit_masked`, and `visit_masked` calls the
    // analyzer — so it is traversal *plus* every callback body, and reading it
    // as traversal overstates what a fused walk could ever remove.
    let null = guff_analysis::preorder_null_nanos();
    if null > 0 {
        eprintln!(
            "guff:   of which traversal only: {:.2}s ({:.1}% of preorder CPU); \
             callbacks {:.2}s. NOTE: GUFF_DEBUG_PREORDER_NULL walks everything \
             twice, so this run's other timings are inflated.",
            null as f64 / 1e9,
            null as f64 / nanos as f64 * 100.0,
            (nanos.saturating_sub(null)) as f64 / 1e9,
        );
    }
    // Which arm of `visit_masked` actually served those calls (PERF_TASKS_V8
    // §1). `scanned` alone cannot tell the wide linear scan apart from the
    // recursive-walk fallback: both report the whole window.
    let arms = guff_analysis::preorder_arm_totals();
    if !arms.is_empty() {
        // Every arm is printed, including the zero rows: "the recursive-walk
        // fallback fired 0 times" is the whole point of the table, and a row
        // that vanishes when it is zero cannot say that.
        eprintln!("guff: preorder arm taken (of {calls} calls):");
        for (name, n) in arms {
            eprintln!(
                "  {name:>32} {n:>10} calls ({:.1}%)",
                n as f64 / calls as f64 * 100.0
            );
        }
    }
    let mut by = PREORDER_BY_ANALYZER.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<(&'static str, u64, u64, u64)> =
        by.iter().map(|(k, (t, n, h))| (*k, *t, *n, *h)).collect();
    rows.sort_by_key(|(_, t, _, _)| std::cmp::Reverse(*t));
    eprintln!("guff: preorder CPU by analyzer (top 20):");
    for (name, ns, nd, nh) in rows.iter().take(20) {
        eprintln!(
            "  {:>30} {:>9.2}s  {:>12} scanned  {:>12} delivered",
            name,
            *ns as f64 / 1e9,
            nd,
            nh,
        );
    }
    by.clear();
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action")
            .field("id", &self.string_id())
            .field("is_root", &self.is_root.load(Ordering::Relaxed))
            .field("deps", &self.deps.len())
            .finish()
    }
}

impl Action {
    pub fn string_id(&self) -> String {
        format!("{}@{}", self.analyzer.name, self.package.pkg_path)
    }

    pub fn result(&self) -> Option<AnalysisResult> {
        self.state
            .lock()
            .unwrap()
            .result
            .as_ref()
            .map(|r| clone_result(r))
    }

    pub fn error(&self) -> Option<String> {
        self.state.lock().unwrap().error.clone()
    }

    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.state.lock().unwrap().diagnostics.clone()
    }

    fn execute(&self) {
        // Hard prerequisites are same-package `requires` (e.g. buildir). Same-analyzer
        // actions on imported packages exist only to produce facts — if those fail
        // (no types/syntax on an export-only dep), continue without their facts
        // rather than aborting the whole action. Otherwise a single untyped import
        // (stdlib / module cache) would silence fact producers like contextcheck
        // on well-typed roots (helm pkg/kube ↔ deployment/util).
        for dep in &self.deps {
            if !Arc::ptr_eq(&dep.package, &self.package) {
                continue;
            }
            if let Some(err) = dep.error() {
                let mut state = self.state.lock().unwrap();
                state.error = Some(format!("failed prerequisites: {err}"));
                return;
            }
        }

        // Non-root fact producers: prefer loading persisted facts instead of
        // re-analyzing (golangci `loadCachedFacts` for non-initial packages).
        // This is the warm-path win when a dependency's issues hit the cache
        // and the package itself is not type-checked this run.
        if !self.is_root.load(Ordering::Relaxed)
            && !self.analyzer.fact_types.is_empty()
            && self.try_load_cached_facts()
        {
            return;
        }

        let mut result_of: std::collections::HashMap<&'static str, Arc<_>> =
            std::collections::HashMap::new();
        let mut inherited: Vec<Arc<Vec<Arc<WireFact>>>> = Vec::new();

        for dep in &self.deps {
            let dep_state = dep.state.lock().unwrap();
            if Arc::ptr_eq(&dep.package, &self.package) {
                if let Some(result) = dep_state.result.as_ref() {
                    // Share the producer's `Arc` — cheap pointer clone, no arena copy.
                    result_of.insert(dep.analyzer.name, Arc::clone(result));
                }
            } else if std::ptr::eq(dep.analyzer, self.analyzer) {
                inherited.push(Arc::clone(&dep_state.outgoing_facts));
            }
        }
        let mut facts = FactStore::default();
        inherit_facts(self, &inherited, &mut facts);
        drop(inherited);

        if self.package.ill_typed && !self.analyzer.run_despite_errors {
            let mut state = self.state.lock().unwrap();
            state.error = Some(format!(
                "analysis skipped: package {} is ill-typed",
                self.package.pkg_path
            ));
            // DEBUG: surface typecheck errors once per package when skipping.
            static ILL_TYPED_DEBUG: std::sync::LazyLock<bool> =
                std::sync::LazyLock::new(|| std::env::var_os("GUFF_DEBUG_ILL_TYPED").is_some());
            if *ILL_TYPED_DEBUG {
                static ONCE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
                    std::sync::OnceLock::new();
                let seen = ONCE.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
                let mut g = seen.lock().unwrap();
                if g.insert(self.package.pkg_path.clone()) {
                    eprintln!(
                        "guff: ill_typed {} ({} errors):",
                        self.package.pkg_path,
                        self.package.errors.len()
                    );
                    // Resolve each error's position through the package's own
                    // FileSet — the raw offsets are into the shared position
                    // space and are useless on their own.
                    let fset = self.package.fset.clone();
                    for e in self.package.errors.iter().take(20) {
                        let at = match (&fset, e.pos.parse::<i64>()) {
                            (Some(fs), Ok(off)) => {
                                let p = fs.position(guff::position::Pos(off));
                                if p.filename.is_empty() {
                                    e.pos.clone()
                                } else {
                                    format!("{}:{}:{}", p.filename, p.line, p.column)
                                }
                            }
                            _ => e.pos.clone(),
                        };
                        eprintln!("  {at}: {} ({:?})", e.msg, e.kind);
                    }
                }
            }
            return;
        }

        let fset = self
            .package
            .fset
            .clone()
            .unwrap_or_else(FileSet::new);
        let types_sizes = self.package.types_sizes.unwrap_or_else(default_sizes);
        let mut diagnostics = Vec::new();

        // Isolate linter panics: a bug in one analyzer on one package must not
        // unwind the rayon worker and abort the whole run (which surfaces as
        // "lint worker exited without a result"). Catch the panic here and turn
        // it into an ordinary action error, exactly as `Cargo.toml`'s
        // `panic = "unwind"` note promises. Dependents see the error and skip.
        let run_result = {
            let mut pass = PassInput {
                analyzer: self.analyzer,
                fset: &fset,
                files: &self.package.syntax,
                pkg: &self.package,
                pkg_arc: Some(Arc::clone(&self.package)),
                types_info: self.package.types_info.as_deref(),
                types_sizes,
                diagnostics: &mut diagnostics,
                result_of,
                facts: &mut facts,
                settings: Arc::clone(&self.settings),
            }
            .build();

            let start = timing_enabled().then(std::time::Instant::now);
            let pre_before = guff_analysis::preorder_thread_totals();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (self.analyzer.run)(&mut pass)
            }));
            if let Some(start) = start {
                let nanos = start.elapsed().as_nanos();
                record_analyzer_time(self.analyzer.name, nanos);
                record_package_time(&self.package.pkg_path, self.analyzer.name, start, nanos);
                let pre_after = guff_analysis::preorder_thread_totals();
                record_preorder_share(
                    self.analyzer.name,
                    pre_after.2.saturating_sub(pre_before.2),
                    pre_after.1.saturating_sub(pre_before.1),
                    pre_after.3.saturating_sub(pre_before.3),
                );
            }
            r
        };
        let run_result = match run_result {
            Ok(result) => result,
            Err(payload) => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                state.error = Some(format!(
                    "analyzer {} panicked on {}: {}",
                    self.analyzer.name,
                    self.package.pkg_path,
                    panic_message(&payload),
                ));
                return;
            }
        };
        let outgoing = Arc::new(match self.package.type_artifacts.as_ref() {
            Some(arts) => outgoing_facts(facts, arts, &self.package.pkg_path),
            None => Vec::new(),
        });
        if let Some(cache) = &self.cache {
            // A failed run persists nothing: a cached (empty) fact set would
            // let the next run skip this action and lose the error with it.
            if !self.analyzer.fact_types.is_empty() && run_result.is_ok() {
                let _ = cache.put_facts(
                    &self.package,
                    HashMode::NeedAllDeps,
                    self.analyzer.name,
                    Arc::clone(&outgoing),
                );
            }
        }
        let mut state = self.state.lock().unwrap();
        match run_result {
            Ok(Some(result)) => {
                state.result = Some(Arc::new(result));
                state.diagnostics = diagnostics;
                state.outgoing_facts = outgoing;
            }
            Ok(None) => {
                state.diagnostics = diagnostics;
                state.outgoing_facts = outgoing;
            }
            Err(err) => {
                state.error = Some(err);
            }
        }
    }

    /// Load persisted facts for this non-root action. Returns true on hit.
    fn try_load_cached_facts(&self) -> bool {
        let Some(cache) = &self.cache else {
            return false;
        };
        ensure_builtin_fact_decoders();
        let Ok(facts) =
            cache.get_facts(&self.package, HashMode::NeedAllDeps, self.analyzer.name)
        else {
            return false;
        };
        let mut state = self.state.lock().unwrap();
        state.outgoing_facts = facts;
        true
    }
}

/// Inherit facts from the same-analyzer dependency actions into `dst`.
///
/// A dependency's list is made once — when its action finished, or when it was
/// read from the cache — and every importer resolves the same facts against its
/// own arena. All dependencies are resolved together because most of what they
/// carry is the same facts (V9-116, V9-118, V9-119).
fn inherit_facts(self_act: &Action, inherited: &[Arc<Vec<Arc<WireFact>>>], dst: &mut FactStore) {
    let Some(dst_arts) = self_act.package.type_artifacts.as_ref() else {
        return;
    };
    let sources: Vec<&[Arc<WireFact>]> = inherited
        .iter()
        .filter(|facts| !facts.is_empty())
        .map(|facts| facts.as_slice())
        .collect();
    inherit_facts_into(&sources, dst_arts, dst);
}

/// Extract a human-readable message from a caught panic payload.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// Result graph from a round of analysis.
#[derive(Debug, Default)]
pub struct Graph {
    pub roots: Vec<Arc<Action>>,
    all: Vec<Arc<Action>>,
}

impl Graph {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn all_actions(&self) -> &[Arc<Action>] {
        &self.all
    }

    /// The errors built with [`guff_analysis::run_failure`], from any action —
    /// a dependency's included, as golangci's `extract` visits the whole graph
    /// — rendered `analyzer: message` like upstream's
    /// `fmt.Errorf("%s: %w", act.Analyzer.Name, act.Err)`. Dependencies come
    /// before their importers. A non-empty answer means the run failed.
    pub fn run_failures(&self) -> Vec<String> {
        let mut out = Vec::new();
        for act in &self.all {
            if let Some(err) = act.error() {
                if let Some(msg) = guff_analysis::as_run_failure(&err) {
                    // A configuration failure is upstream's pre-run, which
                    // fails the metalinter before any analyzer runs: it goes
                    // first, worded as `MetaLinter.Run` wraps it.
                    let line = match guff_analysis::config_failure_message(msg) {
                        Some(cfg) => {
                            let line = format!(
                                "failed to pre-run {}: failed to configure analyzers: {cfg}",
                                act.analyzer.name
                            );
                            if !out.contains(&line) {
                                out.insert(0, line);
                            }
                            continue;
                        }
                        None => format!("{}: {}", act.analyzer.name, msg),
                    };
                    if !out.contains(&line) {
                        out.push(line);
                    }
                }
            }
        }
        out
    }

    /// Diagnostics from the root actions, de-duplicated the way golangci-lint
    /// does it.
    ///
    /// Upstream keys on `(token.Position, *analysis.Analyzer, message)` while
    /// extracting them (`pkg/goanalysis/runner.go`, "De-duplicate diagnostics
    /// by position"). The reason it gives is a file that belongs to two
    /// packages — `foo` and `foo.test` — which guff avoids one step earlier in
    /// `filter_duplicate_packages`; but the same rule also collapses a pair one
    /// analyzer makes twice about one line, and that half is not covered
    /// anywhere else. SA5003 reports a `defer` once per enclosing infinite
    /// loop, so `for { for { defer f() } }` is two identical diagnostics
    /// upstream renders as one, and `guff run` printed the line twice.
    ///
    /// The key deliberately does not carry the package: two roots reporting the
    /// same analyzer, position and message are one finding to a reader, whatever
    /// package produced them. It does carry the column override, because that is
    /// what the issue is rendered with.
    pub fn root_diagnostics(&self) -> Vec<(String, Diagnostic)> {
        let mut seen: HashSet<(&'static str, u32, Option<u32>, String)> = HashSet::default();
        let mut out = Vec::new();
        for root in &self.roots {
            for diag in root.diagnostics() {
                if !seen.insert((
                    root.analyzer.name,
                    diag.pos,
                    diag.column,
                    diag.message.clone(),
                )) {
                    continue;
                }
                out.push((root.string_id(), diag));
            }
        }
        out
    }
}

/// Builds and executes the action graph.
///
/// Port of `checker.Analyze`.
pub fn analyze(
    analyzers: &[&'static Analyzer],
    packages: &[Arc<Package>],
    sequential: bool,
) -> Result<Graph, ValidateError> {
    analyze_with_settings(
        analyzers,
        packages,
        sequential,
        None,
        Arc::new(SettingsBag::default()),
        None,
    )
}

/// The type-checked package for an import stub, or the stub itself.
///
/// The second lookup is the one that is easy to miss:
/// `guff_packages::filter_duplicate_packages` drops the plain `P` when
/// `P [P.test]` is loaded beside it, so an importer's `Imports["P"]` names an id
/// that no longer exists anywhere. The variant is P's files plus P's `_test.go`
/// files in the same package — the same declarations, so the same facts.
///
/// The last lookups are for an external test package. `P_test [P.test]`
/// imports `Q [P.test]`, the copy of Q recompiled against `P [P.test]`,
/// whenever Q imports P. Only the producers of [`TypedImports::All`] have those
/// copies type-checked; for the others the copy is Q's own files again, so Q
/// has its facts. The edge has to exist: a function's facts reach only the
/// packages that import it directly (`exported_from` in `guff_analysis`).
fn typed_import<'a>(
    typed_by_id: Option<&'a std::collections::HashMap<String, Arc<Package>>>,
    stub: &'a Arc<Package>,
) -> &'a Arc<Package> {
    let Some(map) = typed_by_id else {
        return stub;
    };
    let by_id = |id: &str| {
        map.get(id)
            .or_else(|| map.get(&guff_packages::same_package_test_variant_id(id)))
    };
    by_id(&stub.id)
        .or_else(|| by_id(stub.id.split_once(" [")?.0))
        .unwrap_or(stub)
}

/// Whether `pkg` imports a package recompiled for a test that was not
/// type-checked itself, so [`typed_import`] resolves it to another package.
fn imports_untyped_copy(
    typed_by_id: Option<&std::collections::HashMap<String, Arc<Package>>>,
    pkg: &Package,
) -> bool {
    typed_by_id.is_some_and(|map| {
        pkg.imports
            .values()
            .any(|dep| dep.id.contains(" [") && !map.contains_key(&dep.id))
    })
}

/// Which fact producers follow an import to its type-checked package.
///
/// Following an edge costs more than the fact: the importer's analyzers wait
/// for every import's producer, so the results they hold — `buildir`'s SSA
/// above all — live longer. With every producer following them, a `./...`
/// run on prometheus and jaeger held about 190 MB more at peak, for no finding
/// that changed. `Sched::new`'s ordering edges take back most of that for a
/// producer that requires `buildir` (`fact_purity` was +170 MB on jaeger
/// without them, +0 with them; prometheus +40 MB).
///
/// guff_lint names the producers whose facts change findings: a print
/// wrapper (printf), a function that cannot return (ctrlflow, read by
/// unparam) or a pure one (purity, read by SA4017), declared in one package of
/// the module and called from another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TypedImports {
    /// Every fact producer (the same-module expansion contextcheck needs).
    #[default]
    All,
    /// Only the named analyzers.
    Only(&'static [&'static str]),
}

impl TypedImports {
    fn for_analyzer<'a>(
        self,
        analyzer: &Analyzer,
        typed_by_id: Option<&'a std::collections::HashMap<String, Arc<Package>>>,
    ) -> Option<&'a std::collections::HashMap<String, Arc<Package>>> {
        match self {
            TypedImports::All => typed_by_id,
            TypedImports::Only(names) if names.contains(&analyzer.name) => typed_by_id,
            TypedImports::Only(_) => None,
        }
    }
}

/// Like [`analyze`], but forwards a shared [`SettingsBag`] into every [`Pass`].
pub fn analyze_with_settings(
    analyzers: &[&'static Analyzer],
    packages: &[Arc<Package>],
    sequential: bool,
    concurrency: Option<usize>,
    settings: Arc<SettingsBag>,
    cache: Option<Arc<IssueCache>>,
) -> Result<Graph, ValidateError> {
    analyze_with_typed_imports(
        analyzers,
        packages,
        sequential,
        concurrency,
        settings,
        cache,
        None,
        TypedImports::All,
        false,
    )
}

/// Like [`analyze_with_settings`], plus the table that resolves an import to the
/// type-checked package of the same id.
///
/// `Package.imports` holds what the driver reported: metadata stubs with no
/// syntax and no type artifacts. Fact producers need the type-checked instance —
/// a stub cannot be analysed, so no action is scheduled for it and every package
/// fact it would have exported is invisible to its importers. Resolving here
/// rather than rewriting the packages themselves is deliberate: a `Package`
/// carries its whole `Vec<File>` of syntax, and rebuilding one per import edge
/// cost +36% peak RSS on jaeger.
///
/// A stub whose id is absent from the table resolves to `P [P.test]`, the
/// same-package test variant, because that is the id
/// `guff_packages::filter_duplicate_packages` keeps when both are loaded — and
/// an importer's `Imports["P"]` still names the plain `P` that it dropped.
pub fn analyze_with_typed_imports(
    analyzers: &[&'static Analyzer],
    packages: &[Arc<Package>],
    sequential: bool,
    concurrency: Option<usize>,
    settings: Arc<SettingsBag>,
    cache: Option<Arc<IssueCache>>,
    typed_by_id: Option<Arc<std::collections::HashMap<String, Arc<Package>>>>,
    typed_imports: TypedImports,
    release_syntax: bool,
) -> Result<Graph, ValidateError> {
    validate(analyzers)?;
    ensure_builtin_fact_decoders();

    let mut actions: HashMap<(*const Analyzer, String), Arc<Action>> = HashMap::default();
    let mut all: Vec<Arc<Action>> = Vec::new();
    // The keys currently being built, for the cycle guard inside `mk_action`.
    let mut on_stack: HashSet<(*const Analyzer, String)> = HashSet::default();

    /// `None` means "this edge closes a cycle" — see `on_stack`.
    #[allow(clippy::too_many_arguments)]
    fn mk_action(
        analyzer: &'static Analyzer,
        package: Arc<Package>,
        settings: &Arc<SettingsBag>,
        cache: &Option<Arc<IssueCache>>,
        typed_by_id: Option<&std::collections::HashMap<String, Arc<Package>>>,
        typed_imports: TypedImports,
        actions: &mut HashMap<(*const Analyzer, String), Arc<Action>>,
        all: &mut Vec<Arc<Action>>,
        on_stack: &mut HashSet<(*const Analyzer, String)>,
    ) -> Option<Arc<Action>> {
        let key = (analyzer as *const Analyzer, package.id.clone());
        if let Some(act) = actions.get(&key) {
            return Some(Arc::clone(act));
        }
        // The memo above is written *after* the recursion returns, so a cycle
        // in the graph this walks is an infinite recursion rather than a hit.
        // go/analysis never needs this guard because the graph it walks cannot
        // cycle: go/packages gives every test binary its own variant of every
        // package on the path to the package under test, so
        // `test [pkg/pod.test]` and `test [test.test]` are different nodes.
        //
        // guff collapses those variants — `filter_duplicate_packages` keeps one
        // package per path, which is a test variant when both were loaded, and
        // the block comment above this function explains why an importer's
        // `Imports["P"]` then resolves to it. Collapsing is what closes the
        // cycle: on `tektoncd/pipeline ./...`, `pkg/pod [pkg/pod.test]` imports
        // `.../test`, which resolves to `test [test.test]`, which imports
        // `.../pkg/pod`, which resolves straight back. guff recursed between
        // those two until the worker thread's stack ran out — measured on
        // 2026-08-29 as an abort with no message a user could act on ("has
        // overflowed its stack"), and still an abort with the stack at 128 MiB,
        // which is what showed this is a cycle and not a deep graph.
        //
        // Dropping the back edge is the only answer available here: an action
        // graph with a cycle in it has no execution order at all, so the
        // alternative to losing one fact dependency is losing the whole run.
        // What is lost is a dependency the real graph does not have either —
        // upstream's `pkg/pod [pkg/pod.test]` depends on `test [pkg/pod.test]`,
        // a package guff never built.
        if on_stack.contains(&key) {
            return None;
        }
        on_stack.insert(key.clone());

        let mut deps = Vec::new();
        for req in &analyzer.requires {
            deps.extend(mk_action(
                req,
                Arc::clone(&package),
                settings,
                cache,
                typed_by_id,
                typed_imports,
                actions,
                all,
                on_stack,
            ));
            if analyzer_schedules_import_facts(req, settings) {
                let mut paths: Vec<String> = package.imports.keys().cloned().collect();
                paths.sort();
                for path in paths {
                    if let Some(dep_pkg) = package.imports.get(&path) {
                        let dep_pkg = typed_import(typed_imports.for_analyzer(req, typed_by_id), dep_pkg);
                        // Fact producers need a typechecked package (SSA). Skip
                        // export-only / not-yet-typed import stubs.
                        if dep_pkg.type_artifacts.is_none() {
                            continue;
                        }
                        deps.extend(mk_action(
                            req,
                            Arc::clone(dep_pkg),
                            settings,
                            cache,
                            typed_by_id,
                            typed_imports,
                            actions,
                            all,
                            on_stack,
                        ));
                    }
                }
            }
        }

        if analyzer_schedules_import_facts(analyzer, settings) {
            let mut paths: Vec<String> = package.imports.keys().cloned().collect();
            paths.sort();
            for path in paths {
                if let Some(dep_pkg) = package.imports.get(&path) {
                    let dep_pkg = typed_import(typed_imports.for_analyzer(analyzer, typed_by_id), dep_pkg);
                    if dep_pkg.type_artifacts.is_none() {
                        continue;
                    }
                    deps.extend(mk_action(
                        analyzer,
                        Arc::clone(dep_pkg),
                        settings,
                        cache,
                        typed_by_id,
                        typed_imports,
                        actions,
                        all,
                        on_stack,
                    ));
                }
            }
        }

        let act = Arc::new(Action {
            analyzer,
            package,
            is_root: std::sync::atomic::AtomicBool::new(false),
            deps,
            settings: Arc::clone(settings),
            cache: cache.clone(),
            state: Mutex::new(ActionState::default()),
        });
        on_stack.remove(&key);
        actions.insert(key, Arc::clone(&act));
        all.push(Arc::clone(&act));
        Some(act)
    }

    let mut roots = Vec::new();
    // Import-gate skip/keep counters (debug only). Keys are analyzer names.
    let mut gate_skip: HashMap<&'static str, usize> = HashMap::default();
    let mut gate_keep: HashMap<&'static str, usize> = HashMap::default();
    // One memo for the whole pass: the transitive-import queries below are
    // repeated for every (analyzer, package) pair.
    let mut dep_memo = DepMemo::default();
    // Packages importing an untyped recompiled copy are walked last. Which edge
    // of a cycle `on_stack` drops depends on where the walk enters it, and the
    // copy stands for a package that may be on a cycle the real graph does not
    // have. Nothing imports these packages, so last means their extra edges
    // decide nothing for the others. `roots` keeps the order of `packages`.
    let (last, first): (Vec<usize>, Vec<usize>) = (0..packages.len())
        .partition(|&i| imports_untyped_copy(typed_by_id.as_deref(), &packages[i]));
    let mut pkg_roots: Vec<Option<Arc<Action>>> = vec![None; packages.len()];
    for &analyzer in analyzers {
        for &i in first.iter().chain(&last) {
            let pkg = &packages[i];
            if !analyzer_applies_to_package(analyzer, pkg, &mut dep_memo) {
                *gate_skip.entry(analyzer.name).or_default() += 1;
                continue;
            }
            if matches!(
                analyzer.name,
                "testifylint"
                    | "exptostd"
                    | "sloglint"
                    | "loggercheck"
                    | "fatcontext"
                    | "lostcancel"
                    | "SA1012"
                    | "SA1029"
                    | "SA1032"
                    | "SA1017"
                    | "SA1027"
                    | "SA1020"
                    | "SA1002"
                    | "SA1004"
                    | "SA1015"
                    | "SA1000"
                    | "atomic"
                    | "sigchanyzer"
                    | "httpresponse"
                    | "defers"
                    | "timeformat"
                    | "cgocall"
                    | "slog"
                    | "errorsas"
                    | "unmarshal"
            ) {
                *gate_keep.entry(analyzer.name).or_default() += 1;
            }
            // `on_stack` is empty at every root, so this can only be `None`
            // for a root that is its own ancestor, which is not a thing.
            let Some(act) = mk_action(
                analyzer,
                Arc::clone(pkg),
                &settings,
                &cache,
                typed_by_id.as_deref(),
                typed_imports,
                &mut actions,
                &mut all,
                &mut on_stack,
            ) else {
                continue;
            };
            act.is_root.store(true, Ordering::Relaxed);
            pkg_roots[i] = Some(act);
        }
        roots.extend(pkg_roots.iter_mut().filter_map(Option::take));
    }
    if timing_enabled() {
        report_import_gate("testifylint", &gate_keep, &gate_skip, "no testify import");
        report_import_gate(
            "exptostd",
            &gate_keep,
            &gate_skip,
            "no x/exp/{maps,slices,constraints} import",
        );
        report_import_gate("sloglint", &gate_keep, &gate_skip, "no log/slog import");
        report_import_gate(
            "loggercheck",
            &gate_keep,
            &gate_skip,
            "no known logger import",
        );
        report_import_gate("fatcontext", &gate_keep, &gate_skip, "no context import");
        report_import_gate("lostcancel", &gate_keep, &gate_skip, "no context import");
        report_import_gate("SA1012", &gate_keep, &gate_skip, "no context import");
        report_import_gate("SA1029", &gate_keep, &gate_skip, "no context import");
        report_import_gate("atomic", &gate_keep, &gate_skip, "no sync/atomic import");
        report_import_gate("SA1027", &gate_keep, &gate_skip, "no sync/atomic import");
        report_import_gate("sigchanyzer", &gate_keep, &gate_skip, "no os/signal import");
        report_import_gate("SA1017", &gate_keep, &gate_skip, "no os/signal import");
        report_import_gate("httpresponse", &gate_keep, &gate_skip, "no net/http import");
        report_import_gate("SA1020", &gate_keep, &gate_skip, "no net/http import");
        report_import_gate("defers", &gate_keep, &gate_skip, "no time import");
        report_import_gate("timeformat", &gate_keep, &gate_skip, "no time import");
        report_import_gate("SA1002", &gate_keep, &gate_skip, "no time import");
        report_import_gate("SA1004", &gate_keep, &gate_skip, "no time import");
        report_import_gate("SA1015", &gate_keep, &gate_skip, "no time import");
        report_import_gate("cgocall", &gate_keep, &gate_skip, "no cgo import");
        report_import_gate("slog", &gate_keep, &gate_skip, "no log/slog import");
        report_import_gate("errorsas", &gate_keep, &gate_skip, "no errors import");
        report_import_gate("SA1032", &gate_keep, &gate_skip, "no errors import");
        report_import_gate("unmarshal", &gate_keep, &gate_skip, "no encoding/* import");
        report_import_gate("SA1000", &gate_keep, &gate_skip, "no regexp import");
    }

    exec_all(&roots, sequential, concurrency, release_syntax);
    report_analyzer_timing();

    for act in &all {
        if !act.is_root.load(Ordering::Relaxed) {
            let mut state = act.state.lock().unwrap();
            state.result = None;
        }
    }

    Ok(Graph { roots, all })
}

/// Whether a root analyzer should be scheduled for `package`.
///
/// Whether this analyzer should run on imported packages to produce facts for
/// importers. Default: any analyzer with non-empty `fact_types`.
///
/// `modernize` advertises `NewLikeFact` for the `newexpr` check only. When that
/// check is disabled (settings flag from guff-lint), skip the import fan-out —
/// otherwise modernize runs on every transitive import (~1000 extra actions on
/// prometheus) with no consumer for the facts.
fn analyzer_schedules_import_facts(analyzer: &Analyzer, settings: &SettingsBag) -> bool {
    if analyzer.fact_types.is_empty() {
        return false;
    }
    if analyzer.name == "modernize" {
        return settings
            .get::<bool>("modernize_schedule_facts")
            .copied()
            .unwrap_or(true);
    }
    true
}

/// Import-gated skips must preserve findings: only omit analyzers that cannot
/// produce diagnostics without a given import. `buildir` is *not* gated here —
/// many staticcheck SA checks require it regardless of testify.
fn analyzer_applies_to_package(analyzer: &Analyzer, package: &Package, memo: &mut DepMemo) -> bool {
    match analyzer.name {
        "testifylint" => package_imports_prefix(package, "github.com/stretchr/testify"),
        // exptostd only rewrites `golang.org/x/exp/{maps,slices,constraints}`.
        "exptostd" => {
            package_imports_prefix(package, "golang.org/x/exp/maps")
                || package_imports_prefix(package, "golang.org/x/exp/slices")
                || package_imports_prefix(package, "golang.org/x/exp/constraints")
        }
        // sloglint / govet slog inspect `log/slog` APIs, but a `*slog.Logger`
        // handle is routinely built by a helper package and passed in, so the
        // call site's own file need not import `log/slog`. Gate on the
        // transitive closure — an http interceptor that calls
        // `logging.FromContext(ctx).WarnContext(...)` has no direct import.
        "sloglint" | "slog" => package_depends_on_prefix(package, "log/slog", memo),
        // loggercheck only fires on kitlog / klog / logr / slog / zap call
        // sites; same handle-passed-in caveat as sloglint.
        "loggercheck" => package_has_loggercheck_import(package, memo),
        "zerologlint" => package_depends_on_prefix(package, "github.com/rs/zerolog", memo),
        // fatcontext / lostcancel / SA1012 / SA1029 only look at `context` APIs.
        "fatcontext" | "lostcancel" | "SA1012" | "SA1029" => {
            package_imports_prefix(package, "context")
        }
        // errors.As / errors.Is only.
        "errorsas" | "SA1032" => package_imports_prefix(package, "errors"),
        // Analyzers that only fire on call sites in these packages.
        "atomic" | "SA1027" => package_imports_prefix(package, "sync/atomic"),
        "sigchanyzer" | "SA1017" => package_imports_prefix(package, "os/signal"),
        "httpresponse" | "SA1020" => package_imports_prefix(package, "net/http"),
        "defers" | "timeformat" | "SA1002" | "SA1004" | "SA1015" => {
            package_imports_prefix(package, "time")
        }
        "SA1000" | "SA6000" => package_imports_prefix(package, "regexp"),
        "SA1003" => package_imports_prefix(package, "encoding/binary"),
        "SA1007" => package_imports_prefix(package, "net/url"),
        "SA1014" | "SA1026" | "SA9005" => {
            package_imports_prefix(package, "encoding/json")
                || package_imports_prefix(package, "encoding/xml")
        }
        "SA1016" => package_imports_prefix(package, "os/signal"),
        "SA1028" => package_imports_prefix(package, "sort"),
        "SA1030" => package_imports_prefix(package, "strconv"),
        "SA1031" => {
            package_imports_prefix(package, "encoding/hex")
                || package_imports_prefix(package, "encoding/base64")
                || package_imports_prefix(package, "encoding/base32")
        }
        "durationcheck" => package_imports_prefix(package, "time"),
        "ginkgolinter" => {
            package_imports_prefix(package, "github.com/onsi/ginkgo")
                || package_imports_prefix(package, "github.com/onsi/gomega")
        }
        "clickhouselint" => {
            package_imports_prefix(package, "github.com/ClickHouse/clickhouse-go")
        }
        "unmarshal" => {
            package_imports_prefix(package, "encoding/json")
                || package_imports_prefix(package, "encoding/xml")
                || package_imports_prefix(package, "encoding/asn1")
                || package_imports_prefix(package, "encoding/gob")
        }
        // Upstream: `typesinternal.Imports(pass.Pkg, "runtime/cgo")`. The
        // cooked files of a cgo package import it from `_cgo_gotypes.go`,
        // but the lister records that import in Deps only (and drops "C"),
        // so `has_cgo` stands in for it. Gating on "C" in `imports` skipped
        // every cgo package.
        "cgocall" => package.has_cgo || package.imports.contains_key("runtime/cgo"),
        _ => true,
    }
}

fn report_import_gate(
    name: &str,
    keep: &HashMap<&'static str, usize>,
    skip: &HashMap<&'static str, usize>,
    reason: &str,
) {
    let k = keep.get(name).copied().unwrap_or(0);
    let s = skip.get(name).copied().unwrap_or(0);
    if k == 0 && s == 0 {
        return;
    }
    eprintln!("guff:   {name} schedule keep={k} skip={s} ({reason})");
}

fn package_has_loggercheck_import(package: &Package, memo: &mut DepMemo) -> bool {
    [
        "github.com/go-kit/log",
        "github.com/go-kit/kit/log",
        "k8s.io/klog",
        "github.com/go-logr/logr",
        "log/slog",
        "go.uber.org/zap",
    ]
    .iter()
    .any(|prefix| package_depends_on_prefix(package, prefix, memo))
}

/// True when `prefix` is in the package's **transitive** dependency closure.
///
/// Needed for linters whose subject is a *value* (a logger handle) that another
/// package can construct and hand over: gating those on a direct import
/// silently drops findings, which [`analyzer_applies_to_package`]'s contract
/// forbids.
///
/// `go list`'s precomputed `deps` is only populated under `NEED_DEPS`, so fall
/// back to walking the `imports` graph. Nodes are shared `Arc<Package>`s and the
/// visited set is keyed by id, so each walk is linear in the closure size.
fn import_path_matches(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Memo for [`package_depends_on_prefix`], shared across one scheduling pass.
///
/// Keyed by node address rather than `Package::id` because synthetic packages
/// (tests, stubs) share an empty id. Entries are only valid while the package
/// graph they were computed from is alive, which is the whole scheduling pass.
#[derive(Default)]
pub(crate) struct DepMemo {
    reaches: HashMap<(usize, &'static str), bool>,
}

/// True when `prefix` is in the package's **transitive** dependency closure.
///
/// Needed for linters whose subject is a *value* (a logger handle) that another
/// package can construct and hand over: gating those on a direct import
/// silently drops findings, which [`analyzer_applies_to_package`]'s contract
/// forbids.
///
/// `go list`'s precomputed `deps` is only populated under `NEED_DEPS`, so this
/// falls back to walking the `imports` graph. Every visited node is memoized,
/// making a full scheduling pass O(V + E) instead of O(V x closure) — without
/// the memo this cost ~10% wall on the prometheus `full` regress profile.
fn package_depends_on_prefix(package: &Package, prefix: &'static str, memo: &mut DepMemo) -> bool {
    fn reaches(
        pkg: &Package,
        prefix: &'static str,
        memo: &mut DepMemo,
        on_stack: &mut HashSet<usize>,
    ) -> bool {
        let key = (std::ptr::from_ref(pkg) as usize, prefix);
        if let Some(&hit) = memo.reaches.get(&key) {
            return hit;
        }
        // Go import graphs are acyclic; guard anyway so a malformed graph
        // cannot spin forever.
        if !on_stack.insert(key.0) {
            return false;
        }
        let mut found = pkg.deps.iter().any(|p| import_path_matches(p, prefix));
        if !found {
            for (path, dep) in &pkg.imports {
                if import_path_matches(path, prefix) || reaches(dep, prefix, memo, on_stack) {
                    found = true;
                    break;
                }
            }
        }
        on_stack.remove(&key.0);
        memo.reaches.insert(key, found);
        found
    }

    if package_imports_prefix(package, prefix) {
        return true;
    }
    reaches(package, prefix, memo, &mut HashSet::default())
}

/// True when `package.imports` contains `prefix` or a subpath of it.
fn package_imports_prefix(package: &Package, prefix: &str) -> bool {
    package.imports.keys().any(|path| {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn topo_postorder(roots: &[Arc<Action>]) -> Vec<Arc<Action>> {
    let mut seen = HashSet::default();
    let mut out = Vec::new();

    fn visit(act: &Arc<Action>, seen: &mut HashSet<usize>, out: &mut Vec<Arc<Action>>) {
        let ptr = Arc::as_ptr(act) as usize;
        if seen.contains(&ptr) {
            return;
        }
        seen.insert(ptr);
        for dep in &act.deps {
            visit(dep, seen, out);
        }
        out.push(Arc::clone(act));
    }

    for root in roots {
        visit(root, &mut seen, &mut out);
    }
    out
}

/// `release_syntax`: free each package's syntax trees and `Info` maps as soon
/// as its last action finishes ([`Sched::release_finished_syntax`]).
/// Destructive — the packages come out of the run with empty `syntax` and no
/// `Info` — so only a caller that analyzes its packages once and never reads
/// their trees or maps afterwards may set it.
pub(crate) fn exec_all(
    roots: &[Arc<Action>],
    sequential: bool,
    concurrency: Option<usize>,
    release_syntax: bool,
) {
    let order = topo_postorder(roots);

    // Reverse-dependency counts, keyed by action pointer: how many not-yet-run
    // actions still consume each action's result. Intermediate results are only
    // read by an action's direct dependents (see `execute`), so once the last
    // dependent has run we drop the result immediately instead of holding every
    // result until the whole run finishes. This matters a lot for `buildir`,
    // whose result (an SSA `Program`) owns a *clone of the full type arena* —
    // on a large multi-package run (e.g. Prometheus) retaining all of them at
    // once dominated peak memory. Roots are never freed here (their diagnostics
    // are collected after the run); the post-run sweep still clears them.
    let remaining = reverse_dep_counts(&order);

    let workers = worker_count(sequential, concurrency);
    if workers <= 1 {
        // One worker, same schedule. `order` is analyzer-major — it runs every
        // package's `inspect`, then every package's `buildir` — which is the
        // shape the parallel path stopped using because it keeps 118 packages'
        // results alive at once. Running the ready queue depth-first instead
        // costs nothing here and takes `-j 1` peak RSS on prometheus `./...`
        // from 2953 MiB to the same neighbourhood as the parallel run.
        let sched = Sched::new(&order, remaining, release_syntax);
        let mut stack: Vec<u32> = sched.initial_ready.clone();
        while let Some(i) = stack.pop() {
            let i = i as usize;
            let act = &sched.order[i];
            act.execute();
            release_finished_deps(act, &sched.remaining);
            sched.release_finished_syntax(act);
            for &d in &sched.dependents[i] {
                if sched.indeg[d as usize].fetch_sub(1, Ordering::AcqRel) == 1 {
                    stack.push(d);
                }
            }
        }
        // Same "cannot happen" guard as the parallel path: a dependency cycle
        // would leave actions unrun, and an analyzer that never runs is a
        // finding that silently disappears.
        for (i, act) in order.iter().enumerate() {
            if sched.indeg[i].load(Ordering::Acquire) != 0 {
                act.execute();
                release_finished_deps(act, &sched.remaining);
            }
        }
        return;
    }

    // Dependency-driven schedule: an action is spawned the moment its last
    // dependency finishes, by the worker that finished it. No global barrier.
    //
    // The wavefront schedule this replaced ran every package's `inspect`, then
    // every package's `gocritic`, and so on: with 118 root packages the phase
    // held 118 live `InspectResult` / `BuildIrResult` / `Index` values at once,
    // because a package's producer result cannot be dropped until its last
    // consumer runs — and under a barrier that consumer is in a later wave, i.e.
    // after every other package has caught up. The per-package table showed it
    // directly: all 118 packages spanned [0.00s..0.79s] of a 0.81s phase.
    // Releasing on the finishing worker instead lets one package run its whole
    // analyzer chain while the results are still hot, so only the packages
    // actually in flight (≈ worker count) are resident. Peak RSS is the point —
    // prometheus `./...` went 3.13 → 2.53 GiB — and the analyze phase also got
    // faster (0.84s → 0.66s wall, 7.2s → 6.0s CPU) because a package's results
    // stay in cache across its own analyzers instead of being revisited a wave
    // later.
    //
    // Rayon's default worker stack (~512 KiB on macOS) is too small for deep SSA
    // / type substitution on large modules; match the main thread's headroom.
    const WORKER_STACK: usize = 8 * 1024 * 1024;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .stack_size(WORKER_STACK)
        .build()
        .expect("rayon thread pool");
    let sched = Sched::new(&order, remaining, release_syntax);
    pool.install(|| {
        rayon::scope(|s| {
            for &i in &sched.initial_ready {
                let sched = &sched;
                s.spawn(move |s| sched.run(s, i as usize));
            }
        })
    });
    // A dependency counter can only fail to reach zero if the graph has a cycle,
    // which `validate` rules out for `requires` and the import graph rules out
    // for facts. If one ever slips through, run the leftovers rather than let an
    // analyzer silently produce no diagnostics — a missing finding is the one
    // outcome this scheduler must never have.
    for (i, act) in order.iter().enumerate() {
        if sched.indeg[i].load(Ordering::Acquire) != 0 {
            act.execute();
            release_finished_deps(act, &sched.remaining);
        }
    }
}

/// The most workers a request gets on a machine with fewer CPUs than this.
const MAX_WORKERS: usize = 256;

/// Worker count for the action DAG. `Some(0)` is golangci-lint's default and
/// means every CPU (`runtime.GOMAXPROCS(0)` changes nothing), the same as
/// `None`: read as a number it would put the whole analysis on one thread.
///
/// A number far above the CPUs is cut: each worker is a thread with its own
/// stack, started up front, and the system refuses them after some thousands.
fn worker_count(sequential: bool, concurrency: Option<usize>) -> usize {
    if sequential {
        return 1;
    }
    // Analyze SSA overlays are small vs the shared seed base; allow full
    // ncpu here. Seed/target typecheck stay on the capped global pool.
    let ncpu = std::thread::available_parallelism().map_or(1, |n| n.get());
    match concurrency {
        None | Some(0) => ncpu,
        Some(n) => n.min(ncpu.max(MAX_WORKERS)),
    }
}

/// Ready-queue state for the dependency-driven analyze schedule.
///
/// `indeg[i]` counts `order[i]`'s not-yet-finished dependencies; the worker that
/// takes it to zero owns spawning it. Edges are counted with multiplicity, so a
/// duplicated dependency decrements twice and still reaches zero exactly once.
struct Sched<'a> {
    order: &'a [Arc<Action>],
    /// `dependents[i]` = indices whose `deps` contain `order[i]`.
    dependents: Vec<Vec<u32>>,
    indeg: Vec<AtomicUsize>,
    /// Outstanding-consumer counts for [`release_finished_deps`].
    remaining: HashMap<usize, AtomicUsize>,
    /// Not-yet-finished actions per package (keyed by `Arc<Package>` pointer),
    /// for [`Sched::release_finished_syntax`]. Empty unless the run asked for
    /// `release_syntax`.
    pkg_left: HashMap<usize, AtomicUsize>,
    /// Actions with no dependencies, grouped so that consecutive entries belong
    /// to the same package. Rayon hands stealing workers consecutive tasks, so
    /// grouping keeps them on one package instead of fanning across all 118 —
    /// the same reason the barrier had to go. Ordering the packages themselves
    /// (longest-processing-time first, by source bytes) was tried and measured
    /// flat on both analyze wall and RSS, so the order stays first-seen.
    initial_ready: Vec<u32>,
}

impl<'a> Sched<'a> {
    fn new(order: &'a [Arc<Action>], remaining: HashMap<usize, AtomicUsize>, release_syntax: bool) -> Self {
        let mut index: HashMap<usize, u32> =
            HashMap::with_capacity_and_hasher(order.len(), Default::default());
        for (i, act) in order.iter().enumerate() {
            index.insert(Arc::as_ptr(act) as usize, i as u32);
        }
        let mut dependents: Vec<Vec<u32>> = vec![Vec::new(); order.len()];
        let mut indeg: Vec<AtomicUsize> = Vec::with_capacity(order.len());
        for (i, act) in order.iter().enumerate() {
            indeg.push(AtomicUsize::new(act.deps.len()));
            for dep in &act.deps {
                // `order` is a topological post-order over the same graph, so
                // every dependency is already indexed.
                if let Some(&d) = index.get(&(Arc::as_ptr(dep) as usize)) {
                    dependents[d as usize].push(i as u32);
                }
            }
        }
        // Ordering-only edges: a fact producer's same-package requirements start
        // after its import-side actions finish. `fact_purity@P` needs
        // `buildir@P` *and* `fact_purity` of every import of P; built as soon as
        // it is ready, `buildir@P`'s SSA would sit in memory for the whole wait
        // down the import chain. These edges add nothing to `deps`, so they
        // carry no facts and hold no result.
        let mut by_key: HashMap<(usize, usize), u32> =
            HashMap::with_capacity_and_hasher(order.len(), Default::default());
        for (i, act) in order.iter().enumerate() {
            by_key.insert(
                (act.analyzer as *const Analyzer as usize, Arc::as_ptr(&act.package) as usize),
                i as u32,
            );
        }
        for act in order {
            let horizontal: Vec<u32> = act
                .deps
                .iter()
                .filter(|dep| {
                    std::ptr::eq(dep.analyzer, act.analyzer) && !Arc::ptr_eq(&dep.package, &act.package)
                })
                .filter_map(|dep| index.get(&(Arc::as_ptr(dep) as usize)).copied())
                .collect();
            if horizontal.is_empty() {
                continue;
            }
            for req in &act.analyzer.requires {
                let key = (*req as *const Analyzer as usize, Arc::as_ptr(&act.package) as usize);
                let Some(&r) = by_key.get(&key) else { continue };
                for &h in &horizontal {
                    indeg[r as usize].fetch_add(1, Ordering::Relaxed);
                    dependents[h as usize].push(r);
                }
            }
        }
        let mut initial_ready: Vec<u32> = (0..order.len() as u32)
            .filter(|&i| indeg[i as usize].load(Ordering::Relaxed) == 0)
            .collect();
        // Group by package (stable within a package, packages in first-seen
        // order) so the initial fan-out does not scatter workers over every
        // package at once. Measured on prometheus `./...`: grouped analyze
        // 0.66-0.68s vs ungrouped 0.68-0.72s; peak RSS is the same either way
        // (that half is the barrier removal, not the order).
        let mut pkg_rank: HashMap<usize, u32> = HashMap::default();
        for &i in &initial_ready {
            let key = Arc::as_ptr(&order[i as usize].package) as usize;
            let next = pkg_rank.len() as u32;
            pkg_rank.entry(key).or_insert(next);
        }
        initial_ready.sort_by_key(|&i| {
            let key = Arc::as_ptr(&order[i as usize].package) as usize;
            (pkg_rank[&key], i)
        });
        let mut pkg_left: HashMap<usize, AtomicUsize> = HashMap::default();
        for act in order.iter().filter(|_| release_syntax) {
            pkg_left
                .entry(Arc::as_ptr(&act.package) as usize)
                .or_insert_with(|| AtomicUsize::new(0))
                .fetch_add(1, Ordering::Relaxed);
        }
        Self {
            order,
            dependents,
            indeg,
            remaining,
            pkg_left,
            initial_ready,
        }
    }

    /// After `act` has run, free its package's syntax trees if it was the
    /// package's last action.
    ///
    /// The trees are read only by the package's own actions — `Pass::files`,
    /// `Pass::pkg`, and the node pointers in its `InspectResult` all come from
    /// `act.package` in [`Action::execute`] — and nothing after analyze reads
    /// them (issues render from `source_files`). Every action still holds its
    /// `Arc<Package>` until the graph is dropped, so without this the trees of
    /// a package that finished in the first 50 ms stay resident through the
    /// whole phase. On prometheus `./...` that is ~100 MiB of peak RSS
    /// (PERF_TASKS_V9 §V9-9). Leftover actions run after a cycle never brought
    /// their package's count to zero, so they cannot see released trees.
    fn release_finished_syntax(&self, act: &Arc<Action>) {
        let Some(left) = self.pkg_left.get(&(Arc::as_ptr(&act.package) as usize)) else {
            return;
        };
        // `AcqRel`: the worker that observes zero must see every other action
        // on this package as finished (their reads happen-before the free).
        if left.fetch_sub(1, Ordering::AcqRel) == 1 {
            // Safety: every action on this `Arc<Package>` has returned from
            // `execute` (the count above), and only those actions borrow its
            // trees — see `Package::syntax`.
            unsafe { act.package.syntax.release() };
            // The `Info` maps likewise: only the package's own actions read
            // `types_info` / `type_artifacts.info` (an importer's fact
            // inheritance reads the dependency's arenas, never its `info`).
            // Both fields hold the same `Arc`, so both must let go; SSA
            // programs that cloned it keep theirs until their action result
            // is released. On prometheus `./...` this is ~45 MiB of peak RSS
            // (PERF_TASKS_V9 §V9-10).
            // Safety: as above — see `Package::types_info`.
            unsafe {
                act.package.types_info.replace(None);
                if let Some(arts) = act.package.type_artifacts.as_ref() {
                    arts.info.replace(Arc::default());
                }
            }
        }
    }

    fn run<'scope>(&'scope self, s: &rayon::Scope<'scope>, i: usize) {
        let act = &self.order[i];
        act.execute();
        release_finished_deps(act, &self.remaining);
        self.release_finished_syntax(act);
        for &d in &self.dependents[i] {
            let d = d as usize;
            // `AcqRel` for the same reason as `release_finished_deps`: the
            // worker that observes zero must see every other dependency's
            // writes to the action state it is about to read.
            if self.indeg[d].fetch_sub(1, Ordering::AcqRel) == 1 {
                s.spawn(move |s| self.run(s, d));
            }
        }
    }
}

/// Counts, per action (keyed by `Arc` pointer), how many actions list it as a
/// dependency — i.e. how many consumers will read its result.
fn reverse_dep_counts(order: &[Arc<Action>]) -> HashMap<usize, AtomicUsize> {
    let mut counts: HashMap<usize, AtomicUsize> = HashMap::with_capacity_and_hasher(order.len(), Default::default());
    for act in order {
        counts
            .entry(Arc::as_ptr(act) as usize)
            .or_insert_with(|| AtomicUsize::new(0));
        for dep in &act.deps {
            counts
                .entry(Arc::as_ptr(dep) as usize)
                .or_insert_with(|| AtomicUsize::new(0))
                .fetch_add(1, Ordering::Relaxed);
        }
    }
    counts
}

/// After `act` has run, decrement each dependency's outstanding-consumer count;
/// when a dependency reaches zero, drop its outgoing facts (only importers read
/// them) and, unless it is a root, its now-unneeded result.
fn release_finished_deps(act: &Arc<Action>, remaining: &HashMap<usize, AtomicUsize>) {
    for dep in &act.deps {
        let Some(count) = remaining.get(&(Arc::as_ptr(dep) as usize)) else {
            continue;
        };
        // `AcqRel` so the thread that observes the transition to zero has seen
        // every other consumer's decrement (and their reads of the result).
        if count.fetch_sub(1, Ordering::AcqRel) == 1 {
            let mut state = dep.state.lock().unwrap();
            state.outgoing_facts = Arc::default();
            if !dep.is_root.load(Ordering::Relaxed) {
                state.result = None;
            }
        }
    }
}

fn clone_result(result: &AnalysisResult) -> AnalysisResult {
    if let Some(inspect) = result.downcast_ref::<guff_analysis::passes::inspect::InspectResult>() {
        return Box::new(inspect.clone());
    }
    if let Some(ir) = result.downcast_ref::<guff_analysis::passes::buildir::BuildIrResult>() {
        return Box::new(ir.clone());
    }
    if let Some(index) = result.downcast_ref::<guff_analysis::passes::typeindex::Index>() {
        return Box::new(index.clone());
    }
    if let Some(depr) = result.downcast_ref::<guff_analysis::DeprecatedResult>() {
        return Box::new(depr.clone());
    }
    if let Some(gen) = result.downcast_ref::<guff_analysis::GeneratedResult>() {
        return Box::new(gen.clone());
    }
    panic!("unsupported AnalysisResult clone; add a clone path for this result type");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_concurrency_means_every_cpu() {
        let ncpu = std::thread::available_parallelism().map_or(1, |n| n.get());
        assert_eq!(worker_count(false, None), ncpu);
        assert_eq!(worker_count(false, Some(0)), ncpu);
        assert_eq!(worker_count(false, Some(3)), 3);
        assert_eq!(worker_count(false, Some(usize::MAX)), ncpu.max(MAX_WORKERS));
        assert_eq!(worker_count(true, Some(0)), 1);
        assert_eq!(worker_count(true, None), 1);
    }
    use guff_analysis::{AnalysisResult, Pass, RunError};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::OnceLock;

    fn pkg_stub(id: &str) -> Arc<Package> {
        Arc::new(Package {
            id: id.to_string(),
            pkg_path: id.split(' ').next().unwrap_or(id).to_string(),
            ..Package::default()
        })
    }

    #[test]
    fn typed_import_prefers_the_exact_id() {
        let typed = pkg_stub("example.com/p");
        let mut map = std::collections::HashMap::new();
        map.insert("example.com/p".to_string(), Arc::clone(&typed));
        let stub = pkg_stub("example.com/p");
        assert!(Arc::ptr_eq(typed_import(Some(&map), &stub), &typed));
    }

    #[test]
    fn typed_import_falls_back_to_the_same_package_test_variant() {
        // What `filter_duplicate_packages` leaves behind: the importer still
        // names `example.com/p`, and only `p [p.test]` was type-checked.
        let variant = pkg_stub("example.com/p [example.com/p.test]");
        let mut map = std::collections::HashMap::new();
        map.insert(
            "example.com/p [example.com/p.test]".to_string(),
            Arc::clone(&variant),
        );
        let stub = pkg_stub("example.com/p");
        assert!(Arc::ptr_eq(typed_import(Some(&map), &stub), &variant));
    }

    #[test]
    fn typed_import_resolves_a_copy_recompiled_for_another_test() {
        let stub = pkg_stub("example.com/q [example.com/p.test]");
        for id in ["example.com/q", "example.com/q [example.com/q.test]"] {
            let typed = pkg_stub(id);
            let mut map = std::collections::HashMap::new();
            map.insert(id.to_string(), Arc::clone(&typed));
            assert!(Arc::ptr_eq(typed_import(Some(&map), &stub), &typed), "{id}");
            // The copy itself wins when it was type-checked.
            let copy = pkg_stub(&stub.id);
            map.insert(stub.id.clone(), Arc::clone(&copy));
            assert!(Arc::ptr_eq(typed_import(Some(&map), &stub), &copy), "{id}");
        }
    }

    #[test]
    fn typed_import_keeps_the_stub_when_nothing_matches() {
        let map = std::collections::HashMap::new();
        let stub = pkg_stub("example.com/q");
        assert!(Arc::ptr_eq(typed_import(Some(&map), &stub), &stub));
        assert!(Arc::ptr_eq(typed_import(None, &stub), &stub));
    }

    /// `c` and `z` import each other from their in-package tests, so one of
    /// the two edges has to go. `a_test`, which comes first and imports the copy
    /// of `z` recompiled for it, must get z's facts without deciding which.
    #[test]
    fn a_recompiled_copy_does_not_decide_which_cycle_edge_is_dropped() {
        fn run(_: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
            Ok(None)
        }
        static FACTS: OnceLock<Analyzer> = OnceLock::new();
        let facts: &'static Analyzer = FACTS.get_or_init(|| Analyzer {
            name: "facts",
            doc: "facts",
            url: "",
            run,
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![guff_analysis::FactTypeId::of::<guff_analysis::StringFact>()],
        });
        let typed = |id: &str, imports: &[(&str, &str)]| {
            let check = guff_types::Checker::new(guff_types::Config::default());
            Arc::new(Package {
                id: id.to_string(),
                pkg_path: id.split(' ').next().unwrap().to_string(),
                imports: imports
                    .iter()
                    .map(|(path, id)| (path.to_string(), pkg_stub(id)))
                    .collect(),
                type_artifacts: Some(guff_packages::TypecheckArtifacts {
                    type_pkg: check.pkg,
                    types: check.types,
                    objects: check.objects,
                    scopes: check.scopes,
                    packages: check.packages,
                    info: Arc::new(check.info.clone()).into(),
                }),
                ..Package::default()
            })
        };
        let packages = [
            typed("a_test [a.test]", &[("z", "z [a.test]")]),
            typed("c [c.test]", &[("z", "z")]),
            typed("z [z.test]", &[("c", "c")]),
        ];
        let by_id = packages.iter().map(|p| (p.id.clone(), Arc::clone(p))).collect();
        let graph = analyze_with_typed_imports(
            &[facts],
            &packages,
            true,
            None,
            Arc::new(SettingsBag::default()),
            None,
            Some(Arc::new(by_id)),
            TypedImports::All,
            false,
        )
        .expect("analyze");
        let edges: Vec<(&str, Vec<&str>)> = graph
            .roots
            .iter()
            .map(|act| {
                let deps = act.deps.iter().map(|d| d.package.id.as_str()).collect();
                (act.package.id.as_str(), deps)
            })
            .collect();
        assert_eq!(
            edges,
            [
                ("a_test [a.test]", vec!["z [z.test]"]),
                ("c [c.test]", vec!["z [z.test]"]),
                ("z [z.test]", vec![]),
            ]
        );
    }

    static ORDER: AtomicUsize = AtomicUsize::new(0);
    static LOG: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

    fn record_run(
        name: &'static str,
    ) -> impl Fn(&mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> + Copy {
        move |_pass: &mut Pass<'_>| {
            LOG.lock().unwrap().push(name);
            ORDER.fetch_add(1, Ordering::SeqCst);
            Ok(None)
        }
    }

    fn c_run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
        record_run("c")(pass)
    }

    fn b_run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
        record_run("b")(pass)
    }

    fn a_run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
        record_run("a")(pass)
    }

    fn analyzer(
        name: &'static str,
        requires: Vec<&'static Analyzer>,
        run: fn(&mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError>,
    ) -> &'static Analyzer {
        static A: OnceLock<Analyzer> = OnceLock::new();
        static B: OnceLock<Analyzer> = OnceLock::new();
        static C: OnceLock<Analyzer> = OnceLock::new();
        match name {
            "a" => A.get_or_init(|| Analyzer {
                name: "a",
                doc: "a",
                url: "",
                run,
                run_despite_errors: false,
                requires,
                fact_types: vec![],
            }),
            "b" => B.get_or_init(|| Analyzer {
                name: "b",
                doc: "b",
                url: "",
                run,
                run_despite_errors: false,
                requires,
                fact_types: vec![],
            }),
            "c" => C.get_or_init(|| Analyzer {
                name: "c",
                doc: "c",
                url: "",
                run,
                run_despite_errors: false,
                requires,
                fact_types: vec![],
            }),
            _ => panic!("unknown test analyzer {name}"),
        }
    }

    fn typechecked_pkg() -> Arc<Package> {
        use guff::position::FileSet;
        use guff_packages::{typecheck_package, LoadMode, TypecheckEnv};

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
        typecheck_package(
            &mut pkg,
            &fset,
            &crate::hash::HashMap::default(),
            &crate::hash::HashMap::default(),
            default_sizes(),
            &TypecheckEnv::default(),
            LoadMode::LOAD_SYNTAX,
        );
        Arc::new(pkg)
    }

    fn noop_run(_pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
        Ok(None)
    }

    #[test]
    fn requirement_of_a_fact_producer_waits_for_its_import_side() {
        static BUILD: OnceLock<Analyzer> = OnceLock::new();
        static FACT: OnceLock<Analyzer> = OnceLock::new();
        let build = BUILD.get_or_init(|| Analyzer {
            name: "build",
            doc: "",
            url: "",
            run: noop_run,
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        });
        let fact = FACT.get_or_init(|| Analyzer {
            name: "fact",
            doc: "",
            url: "",
            run: noop_run,
            run_despite_errors: false,
            requires: vec![build],
            fact_types: vec![],
        });
        let act = |analyzer: &'static Analyzer, package: &Arc<Package>, deps: Vec<Arc<Action>>| {
            Arc::new(Action {
                analyzer,
                package: Arc::clone(package),
                is_root: std::sync::atomic::AtomicBool::new(false),
                deps,
                settings: Arc::new(SettingsBag::default()),
                cache: None,
                state: Mutex::new(ActionState::default()),
            })
        };
        let dep = pkg_stub("example.com/dep");
        let user = pkg_stub("example.com/user");
        let build_dep = act(build, &dep, vec![]);
        let fact_dep = act(fact, &dep, vec![Arc::clone(&build_dep)]);
        let build_user = act(build, &user, vec![]);
        let fact_user = act(fact, &user, vec![Arc::clone(&build_user), Arc::clone(&fact_dep)]);

        let order = topo_postorder(&[fact_user]);
        let idx = |a: &Arc<Action>| order.iter().position(|o| Arc::ptr_eq(o, a)).unwrap() as u32;
        let sched = Sched::new(&order, reverse_dep_counts(&order), false);

        // build@user has no `deps`, but it must not start before fact@dep: its
        // result would be held for the whole wait.
        assert_eq!(sched.initial_ready, vec![idx(&build_dep)]);
        assert!(sched.dependents[idx(&fact_dep) as usize].contains(&idx(&build_user)));
        // Ordering only: no consumer is added, so nothing holds fact@dep longer.
        assert_eq!(
            sched.remaining[&(Arc::as_ptr(&fact_dep) as usize)].load(Ordering::Relaxed),
            1
        );
    }

    #[test]
    fn requires_chain_runs_in_dependency_order() {
        let c = analyzer("c", vec![], c_run);
        let b = analyzer("b", vec![c], b_run);
        let a = analyzer("a", vec![b], a_run);

        *LOG.lock().unwrap() = Vec::new();
        ORDER.store(0, Ordering::SeqCst);

        let pkg = typechecked_pkg();
        let graph = analyze(&[a], std::slice::from_ref(&pkg), true).expect("analyze");
        assert_eq!(graph.roots.len(), 1);
        assert!(graph.roots[0].error().is_none());

        let log = LOG.lock().unwrap().clone();
        assert_eq!(log, vec!["c", "b", "a"]);
    }

    #[test]
    fn package_imports_prefix_matches_module_and_subpath() {
        let mut pkg = Package {
            id: "example.com/p".into(),
            pkg_path: "example.com/p".into(),
            ..Package::default()
        };
        assert!(!package_imports_prefix(&pkg, "github.com/stretchr/testify"));
        pkg.imports.insert(
            "github.com/stretchr/testify/require".into(),
            Arc::new(Package::default()),
        );
        assert!(package_imports_prefix(&pkg, "github.com/stretchr/testify"));
        pkg.imports.clear();
        pkg.imports.insert(
            "github.com/stretchr/testifyextra".into(),
            Arc::new(Package::default()),
        );
        assert!(!package_imports_prefix(&pkg, "github.com/stretchr/testify"));
    }

    #[test]
    fn testifylint_skipped_without_testify_import() {
        let analyzer = Analyzer {
            name: "testifylint",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        let pkg = Package::default();
        assert!(!analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()));
        let mut with_testify = Package::default();
        with_testify.imports.insert(
            "github.com/stretchr/testify/assert".into(),
            Arc::new(Package::default()),
        );
        assert!(analyzer_applies_to_package(&analyzer, &with_testify, &mut DepMemo::default()));
    }

    #[test]
    fn exptostd_skipped_without_x_exp_import() {
        let analyzer = Analyzer {
            name: "exptostd",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        let pkg = Package::default();
        assert!(!analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()));
        // Unrelated x/exp subpackage must not keep the analyzer.
        let mut with_other = Package::default();
        with_other.imports.insert(
            "golang.org/x/exp/slog".into(),
            Arc::new(Package::default()),
        );
        assert!(!analyzer_applies_to_package(&analyzer, &with_other, &mut DepMemo::default()));
        let mut with_maps = Package::default();
        with_maps.imports.insert(
            "golang.org/x/exp/maps".into(),
            Arc::new(Package::default()),
        );
        assert!(analyzer_applies_to_package(&analyzer, &with_maps, &mut DepMemo::default()));
    }

    #[test]
    fn sloglint_skipped_without_slog_import() {
        let analyzer = Analyzer {
            name: "sloglint",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        let pkg = Package::default();
        assert!(!analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()));
        let mut with_slog = Package::default();
        with_slog
            .imports
            .insert("log/slog".into(), Arc::new(Package::default()));
        assert!(analyzer_applies_to_package(&analyzer, &with_slog, &mut DepMemo::default()));
    }

    #[test]
    fn loggercheck_skipped_without_logger_import() {
        let analyzer = Analyzer {
            name: "loggercheck",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        let pkg = Package::default();
        assert!(!analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()));
        let mut with_zap = Package::default();
        with_zap.imports.insert(
            "go.uber.org/zap".into(),
            Arc::new(Package::default()),
        );
        assert!(analyzer_applies_to_package(&analyzer, &with_zap, &mut DepMemo::default()));
        let mut with_slog = Package::default();
        with_slog
            .imports
            .insert("log/slog".into(), Arc::new(Package::default()));
        assert!(analyzer_applies_to_package(&analyzer, &with_slog, &mut DepMemo::default()));
    }

    #[test]
    fn fatcontext_skipped_without_context_import() {
        let analyzer = Analyzer {
            name: "fatcontext",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        let pkg = Package::default();
        assert!(!analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()));
        let mut with_ctx = Package::default();
        with_ctx
            .imports
            .insert("context".into(), Arc::new(Package::default()));
        assert!(analyzer_applies_to_package(&analyzer, &with_ctx, &mut DepMemo::default()));
    }

    #[test]
    fn lostcancel_skipped_without_context_import() {
        let analyzer = Analyzer {
            name: "lostcancel",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        let pkg = Package::default();
        assert!(!analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()));
        let mut with_ctx = Package::default();
        with_ctx
            .imports
            .insert("context".into(), Arc::new(Package::default()));
        assert!(analyzer_applies_to_package(&analyzer, &with_ctx, &mut DepMemo::default()));
    }

    #[test]
    fn logger_gates_accept_transitive_dependencies() {
        // A `*slog.Logger` is usually built by a helper package and handed to
        // the call site, which then never imports `log/slog` itself. Gating on
        // the direct import silently dropped every sloglint finding in an
        // http-interceptor package observed in the wild.
        for name in ["sloglint", "slog", "loggercheck"] {
            let analyzer = Analyzer {
                name,
                doc: "",
                url: "",
                run: |_p| Ok(None),
                run_despite_errors: false,
                requires: vec![],
                fact_types: vec![],
            };

            let mut unrelated = Package::default();
            unrelated
                .imports
                .insert("fmt".into(), Arc::new(Package::default()));
            unrelated.deps = vec!["fmt".into()];
            assert!(
                !analyzer_applies_to_package(&analyzer, &unrelated, &mut DepMemo::default()),
                "{name} should still skip packages with no slog anywhere"
            );

            // Direct import: kept, as before.
            let mut direct = Package::default();
            direct
                .imports
                .insert("log/slog".into(), Arc::new(Package::default()));
            assert!(analyzer_applies_to_package(&analyzer, &direct, &mut DepMemo::default()), "{name}");

            // Only transitive: must now be kept too.
            let mut transitive = Package::default();
            transitive
                .imports
                .insert("example.com/app/logging".into(), Arc::new(Package::default()));
            transitive.deps = vec!["example.com/app/logging".into(), "log/slog".into()];
            assert!(
                analyzer_applies_to_package(&analyzer, &transitive, &mut DepMemo::default()),
                "{name} must run when log/slog is only a transitive dep"
            );
        }
    }

    #[test]
    fn govet_import_gates() {
        let cases: &[(&str, &str)] = &[
            ("atomic", "sync/atomic"),
            ("SA1027", "sync/atomic"),
            ("sigchanyzer", "os/signal"),
            ("SA1017", "os/signal"),
            ("httpresponse", "net/http"),
            ("SA1020", "net/http"),
            ("defers", "time"),
            ("timeformat", "time"),
            ("SA1002", "time"),
            ("SA1004", "time"),
            ("SA1015", "time"),
            ("SA1012", "context"),
            ("SA1029", "context"),
            ("slog", "log/slog"),
            ("errorsas", "errors"),
            ("SA1032", "errors"),
            ("SA1000", "regexp"),
        ];
        for &(name, import) in cases {
            let analyzer = Analyzer {
                name,
                doc: "",
                url: "",
                run: |_p| Ok(None),
                run_despite_errors: false,
                requires: vec![],
                fact_types: vec![],
            };
            let pkg = Package::default();
            assert!(
                !analyzer_applies_to_package(&analyzer, &pkg, &mut DepMemo::default()),
                "{name} should skip without {import}"
            );
            let mut with = Package::default();
            with.imports
                .insert(import.into(), Arc::new(Package::default()));
            assert!(
                analyzer_applies_to_package(&analyzer, &with, &mut DepMemo::default()),
                "{name} should keep with {import}"
            );
        }
        let unmarshal = Analyzer {
            name: "unmarshal",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        assert!(!analyzer_applies_to_package(&unmarshal, &Package::default(), &mut DepMemo::default()));
        let mut with_json = Package::default();
        with_json
            .imports
            .insert("encoding/json".into(), Arc::new(Package::default()));
        assert!(analyzer_applies_to_package(&unmarshal, &with_json, &mut DepMemo::default()));
        let cgocall = Analyzer {
            name: "cgocall",
            doc: "",
            url: "",
            run: |_p| Ok(None),
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        };
        assert!(!analyzer_applies_to_package(&cgocall, &Package::default(), &mut DepMemo::default()));
        // The lister never records "C" as an import: a cgo package is known
        // by `has_cgo`.
        let mut with_c = Package::default();
        with_c
            .imports
            .insert("C".into(), Arc::new(Package::default()));
        assert!(!analyzer_applies_to_package(&cgocall, &with_c, &mut DepMemo::default()));
        let with_cgo = Package {
            has_cgo: true,
            ..Package::default()
        };
        assert!(analyzer_applies_to_package(&cgocall, &with_cgo, &mut DepMemo::default()));
        let mut with_runtime_cgo = Package::default();
        with_runtime_cgo
            .imports
            .insert("runtime/cgo".into(), Arc::new(Package::default()));
        assert!(analyzer_applies_to_package(&cgocall, &with_runtime_cgo, &mut DepMemo::default()));
    }
}
