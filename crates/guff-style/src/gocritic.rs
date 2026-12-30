//! Port of [`github.com/go-critic/go-critic`](https://github.com/go-critic/go-critic)
//! (golangci-lint wrapper: `linters.settings.gocritic`).
//!
//! Implemented checkers (**106** = 34 default + 72 enable-all extras):
//! - original 18: `appendAssign`, `assignOp`, `badCall`, `captLocal`,
//!   `defaultCaseOrder`, `dupArg`, `dupCase`, `elseif`, `exitAfterDefer`,
//!   `flagDeref`, `ifElseChain`, `newDeref`, `singleCaseSwitch`, `sloppyLen`,
//!   `switchTrue`, `underef`, `unslice`, `valSwap`
//! - batch 2: `argOrder`, `badCond`, `dupBranchBody`, `dupSubExpr`, `flagName`,
//!   `mapKey`, `offBy1`, `regexpMust`, `typeSwitchVar`, `unlambda`, `wrapperFunc`
//! - batch 3: `caseOrder`, `codegenComment`, `commentFormatting`,
//!   `deprecatedComment`, `sloppyTypeAssert`
//! - batch 4 (enable-all extras): `deferUnlambda`, `emptyDecl`, `emptyFallthrough`,
//!   `emptyStringTest`, `initClause`, `nilValReturn`, `octalLiteral`, `yodaStyleExpr`
//! - batch 5 (enable-all extras): `builtinShadow`, `builtinShadowDecl`,
//!   `commentedOutImport`, `dupImport`, `filepathJoin`, `paramTypeCombine`,
//!   `rangeAppendAll`, `weakCond`
//! - batch 6 (enable-all extras): `dupOption`, `methodExprCall`, `rangeExprCopy`,
//!   `regexpPattern`, `sortSlice`, `sqlQuery`, `typeAssertChain`
//! - batch 7 (enable-all extras): `badRegexp`
//! - batch 8 (enable-all extras): `truncateCmp`, `typeDefFirst`, `deferInLoop`,
//!   `hexLiteral`, `nestingReduce`, `todoCommentWithoutDetail`, `docStub`,
//!   `unnecessaryBlock`, `sloppyReassign`
//! - batch 9 (enable-all extras; prometheus-enabled ruleguard ports):
//!   `httpNoBody`, `preferDecodeRune`, `indexAlloc`, `stringXbytes`,
//!   `preferFilepathJoin`, `stringsCompare`, `zeroByteRepeat`, `badSorting`,
//!   `sliceClear`
//! - batch 10 (enable-all extra): `preferWriteByte`
//! - batch 11 (enable-all extras): `preferFprint`, `preferStringWriter`,
//!   `syncMapLoadAndDelete`, `dynamicFmtString`, `stringConcatSimplify`,
//!   `badSyncOnceFunc`
//! - batch 12 (enable-all extras): `equalFold`, `sprintfQuotedString`,
//!   `timeExprSimplify`, `appendCombine`, `unnecessaryDefer`, `redundantSprint`
//! - batch 13 (enable-all extras): `typeUnparen`, `importShadow`, `unnamedResult`,
//!   `whyNoLint`, `hugeParam`, `rangeValCopy`
//! - batch 14 (enable-all extras): `ptrToRefParam`, `tooManyResultsChecker`,
//!   `evalOrder`, `unlabelStmt`, `returnAfterHttpError`, `exposedSyncMutex`
//! - batch 15 (enable-all extra): `commentedOutCode`
//! - batch 16 (enable-all extras): `badLock`, `externalErrorReassign`,
//!   `uncheckedInlineErr`, `boolExprSimplify` (doubleNegation / invertComparison /
//!   negatedEquals / combineChecks / removeIncDec / foldRanges)
//! - batch 17 (enable-all extra): `regexpSimplify`
//!
//! Settings: `enable-all` / `disable-all` / `enabled-checks` / `disabled-checks`
//! / `enabled-tags` / `disabled-tags` (prometheus-style `enable-all` +
//! `disabled-checks` works; cli-style `disabled-tags: [style]` too), plus the
//! per-check params in [`GocriticCheckSettings`](crate::GocriticCheckSettings).
//!
//! Messages are emitted through [`report`], which prefixes the checker name the
//! way golangci-lint's wrapper does (`fmt.Sprintf("%s: %s", …)`). The prefix is
//! not cosmetic: a target's own `exclusions.rules` regexes match against it, so
//! a message missing it can only ever be a guff-only finding. Nodes embedded in
//! a message go through [`node_text`] (go/printer), not [`expr_text`], because
//! upstream interpolates them with `astfmt`. The full 104-checker fixture in
//! `tests/testdata/gocritic/` was diffed message-for-message against
//! golangci-lint 2.12 with `gocritic.enable-all`.
//!
//! DEFERRED: remaining enable-all extras (`ruleguard` DSL host),
//! regexpSimplify Go-only spellings (`[][]`) / full quasilyte/regex Value parity,
//! boolExprSimplify SkipChilds (nested dual-report) / SideEffectFree full parity,
//! badRegexp dangling-anchor / flag edge-case full parity with quasilyte/regex,
//! ruleguard's per-check `settings` params (every other checker's are wired),
//! SuggestedFix, caseOrder expression-switch overlap,
//! wrapperFunc/unlambda full type-aware parity,
//! sortSlice SideEffectFree full parity, sqlQuery embedded-field Exec walk,
//! stringXbytes regexp method parity,
//! preferFprint true `types.Implements(io.Writer)` (arity heuristic like QF1012),
//! redundantSprint true `fmt.Stringer` Implements (method-name heuristic).

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use guff::ast::{
    AssignStmt, BasicLit, BinaryExpr, BlockStmt, CallExpr, ChanDir, ChanType, CommentGroup, CompositeLit,
    Decl, DeferStmt, Expr, Field, FieldList, File, ForStmt, FuncDecl, FuncLit, FuncType, Ident,
    IfStmt, ImportSpec, IndexExpr, LabeledStmt, RangeStmt, ReturnStmt, SelectorExpr, SliceExpr,
    ParenExpr, Spec, StarExpr, Stmt, SwitchStmt, TypeAssertExpr, TypeSwitchStmt, UnaryExpr, ValueSpec,
};
use guff::parser::{parse_file, Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_STAMP_NODE_IDS};
use guff::position::{FileSet, Pos, NO_POS};
use guff::printer::PrintNode;
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::code;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_constant::{int64_val, make_from_literal};
use guff_types::alias::unalias_readonly;
use guff_types::api_predicates::{api_identical, api_implements};
use guff_types::arena::{ObjectArena, ObjectData, ObjectId, TypeArena, TypeData};
use guff_types::basic::{
    basic_info, basic_kind, BasicKind, IS_BOOLEAN, IS_FLOAT, IS_INTEGER, IS_STRING,
};
use guff_types::lookup::{lookup_field_or_method, LookupResult};
use guff_types::named::{named_obj, named_type_args};
use guff_types::operand::OperandMode;
use guff_types::predicates::{is_interface, is_type_param};
use guff_types::signature::signature_results;
use guff_types::tuple::{tuple_at, tuple_len};
use guff_types::typestring::type_string;
use guff_types::{default_sizes, Sizes, TypeId};
use regex::Regex;

use crate::options::GocriticOptions;

#[path = "gocritic_bad_regexp.rs"]
mod gocritic_bad_regexp;
#[path = "gocritic_regexp_simplify.rs"]
mod gocritic_regexp_simplify;

/// Checks enabled by default when neither `enable-all` nor `disable-all` is set
/// (golangci-lint stable list ∩ implemented).
const DEFAULT_CHECKS: &[&str] = &[
    "appendAssign",
    "argOrder",
    "assignOp",
    "badCall",
    "badCond",
    "captLocal",
    "caseOrder",
    "codegenComment",
    "commentFormatting",
    "defaultCaseOrder",
    "deprecatedComment",
    "dupArg",
    "dupBranchBody",
    "dupCase",
    "dupSubExpr",
    "elseif",
    "exitAfterDefer",
    "flagDeref",
    "flagName",
    "ifElseChain",
    "mapKey",
    "newDeref",
    "offBy1",
    "regexpMust",
    "singleCaseSwitch",
    "sloppyLen",
    "sloppyTypeAssert",
    "switchTrue",
    "typeSwitchVar",
    "underef",
    "unlambda",
    "unslice",
    "valSwap",
    "wrapperFunc",
];

/// Experimental / opinionated checkers available via `enable-all` or
/// `enabled-checks` (prometheus enable-all coverage).
const ENABLE_ALL_EXTRA_CHECKS: &[&str] = &[
    "appendCombine",
    "badLock",
    "badRegexp",
    "badSorting",
    "badSyncOnceFunc",
    "boolExprSimplify",
    "builtinShadow",
    "builtinShadowDecl",
    "commentedOutCode",
    "commentedOutImport",
    "deferInLoop",
    "deferUnlambda",
    "docStub",
    "dupImport",
    "dupOption",
    "dynamicFmtString",
    "emptyDecl",
    "emptyFallthrough",
    "emptyStringTest",
    "equalFold",
    "evalOrder",
    "exposedSyncMutex",
    "externalErrorReassign",
    "filepathJoin",
    "hexLiteral",
    "httpNoBody",
    "hugeParam",
    "importShadow",
    "indexAlloc",
    "initClause",
    "methodExprCall",
    "nestingReduce",
    "nilValReturn",
    "octalLiteral",
    "paramTypeCombine",
    "preferDecodeRune",
    "preferFilepathJoin",
    "preferFprint",
    "preferStringWriter",
    "preferWriteByte",
    "ptrToRefParam",
    "rangeAppendAll",
    "rangeExprCopy",
    "rangeValCopy",
    "redundantSprint",
    "regexpPattern",
    "regexpSimplify",
    "returnAfterHttpError",
    "sliceClear",
    "sloppyReassign",
    "sortSlice",
    "sprintfQuotedString",
    "sqlQuery",
    "stringConcatSimplify",
    "stringXbytes",
    "stringsCompare",
    "syncMapLoadAndDelete",
    "timeExprSimplify",
    "todoCommentWithoutDetail",
    "tooManyResultsChecker",
    "truncateCmp",
    "typeAssertChain",
    "typeDefFirst",
    "typeUnparen",
    "uncheckedInlineErr",
    "unlabelStmt",
    "unnecessaryBlock",
    "unnecessaryDefer",
    "unnamedResult",
    "weakCond",
    "whyNoLint",
    "yodaStyleExpr",
    "zeroByteRepeat",
];

/// All checkers this port implements (used for `enable-all`).
fn implemented_checks() -> impl Iterator<Item = &'static str> {
    DEFAULT_CHECKS
        .iter()
        .copied()
        .chain(ENABLE_ALL_EXTRA_CHECKS.iter().copied())
}

fn is_implemented(name: &str) -> bool {
    DEFAULT_CHECKS.contains(&name) || ENABLE_ALL_EXTRA_CHECKS.contains(&name)
}

/// go-critic's own tags for every checker this port implements, from
/// `CheckerInfo.Tags` in `checkers/*_checker.go` and `DocTags` in
/// `checkers/rulesdata/rulesdata.go` (go-critic v0.14.4).
///
/// The table has to be **complete and multi-valued**, not a rough grouping:
/// `enabled-tags` unions in every checker carrying the tag, so a missing entry
/// is a silently missing check rather than a cosmetic gap, and most checkers
/// carry two or three tags (`unnamedResult` is style + opinionated +
/// experimental). It is also what [`DEFAULT_CHECKS`] means — see
/// [`is_enabled_by_default`].
const CHECK_TAGS: &[(&str, &[&str])] = &[
    ("appendAssign", &["diagnostic"]),
    ("appendCombine", &["performance"]),
    ("argOrder", &["diagnostic"]),
    ("assignOp", &["style"]),
    ("badCall", &["diagnostic"]),
    ("badCond", &["diagnostic"]),
    ("badLock", &["diagnostic", "experimental"]),
    ("badRegexp", &["diagnostic", "experimental"]),
    ("badSorting", &["diagnostic", "experimental"]),
    ("badSyncOnceFunc", &["diagnostic", "experimental"]),
    ("boolExprSimplify", &["experimental", "style"]),
    ("builtinShadow", &["opinionated", "style"]),
    ("builtinShadowDecl", &["diagnostic", "experimental"]),
    ("captLocal", &["style"]),
    ("caseOrder", &["diagnostic"]),
    ("codegenComment", &["diagnostic"]),
    ("commentFormatting", &["style"]),
    ("commentedOutCode", &["diagnostic", "experimental"]),
    ("commentedOutImport", &["experimental", "style"]),
    ("defaultCaseOrder", &["style"]),
    ("deferInLoop", &["diagnostic", "experimental"]),
    ("deferUnlambda", &["experimental", "style"]),
    ("deprecatedComment", &["diagnostic"]),
    ("docStub", &["experimental", "style"]),
    ("dupArg", &["diagnostic"]),
    ("dupBranchBody", &["diagnostic"]),
    ("dupCase", &["diagnostic"]),
    ("dupImport", &["experimental", "style"]),
    ("dupOption", &["diagnostic", "experimental"]),
    ("dupSubExpr", &["diagnostic"]),
    ("dynamicFmtString", &["diagnostic", "experimental"]),
    ("elseif", &["style"]),
    ("emptyDecl", &["diagnostic", "experimental"]),
    ("emptyFallthrough", &["experimental", "style"]),
    ("emptyStringTest", &["experimental", "style"]),
    ("equalFold", &["experimental", "performance"]),
    ("evalOrder", &["diagnostic", "experimental"]),
    ("exitAfterDefer", &["diagnostic"]),
    ("exposedSyncMutex", &["experimental", "style"]),
    ("externalErrorReassign", &["diagnostic", "experimental"]),
    ("filepathJoin", &["diagnostic", "experimental"]),
    ("flagDeref", &["diagnostic"]),
    ("flagName", &["diagnostic"]),
    ("hexLiteral", &["experimental", "style"]),
    ("httpNoBody", &["experimental", "style"]),
    ("hugeParam", &["performance"]),
    ("ifElseChain", &["style"]),
    ("importShadow", &["opinionated", "style"]),
    ("indexAlloc", &["performance"]),
    ("initClause", &["experimental", "opinionated", "style"]),
    ("mapKey", &["diagnostic"]),
    ("methodExprCall", &["experimental", "style"]),
    ("nestingReduce", &["experimental", "opinionated", "style"]),
    ("newDeref", &["style"]),
    ("nilValReturn", &["diagnostic", "experimental"]),
    ("octalLiteral", &["experimental", "opinionated", "style"]),
    ("offBy1", &["diagnostic"]),
    ("paramTypeCombine", &["opinionated", "style"]),
    ("preferDecodeRune", &["experimental", "performance"]),
    ("preferFilepathJoin", &["experimental", "style"]),
    ("preferFprint", &["experimental", "performance"]),
    ("preferStringWriter", &["experimental", "performance"]),
    ("preferWriteByte", &["experimental", "opinionated", "performance"]),
    ("ptrToRefParam", &["experimental", "opinionated", "style"]),
    ("rangeAppendAll", &["diagnostic", "experimental"]),
    ("rangeExprCopy", &["performance"]),
    ("rangeValCopy", &["performance"]),
    ("redundantSprint", &["experimental", "style"]),
    ("regexpMust", &["style"]),
    ("regexpPattern", &["diagnostic", "experimental"]),
    ("regexpSimplify", &["experimental", "opinionated", "style"]),
    ("returnAfterHttpError", &["diagnostic", "experimental"]),
    ("singleCaseSwitch", &["style"]),
    ("sliceClear", &["experimental", "performance"]),
    ("sloppyLen", &["diagnostic"]),
    ("sloppyReassign", &["diagnostic", "experimental"]),
    ("sloppyTypeAssert", &["diagnostic"]),
    ("sortSlice", &["diagnostic", "experimental"]),
    ("sprintfQuotedString", &["diagnostic", "experimental"]),
    ("sqlQuery", &["diagnostic", "experimental"]),
    ("stringConcatSimplify", &["experimental", "style"]),
    ("stringXbytes", &["performance"]),
    ("stringsCompare", &["experimental", "style"]),
    ("switchTrue", &["style"]),
    ("syncMapLoadAndDelete", &["diagnostic", "experimental"]),
    ("timeExprSimplify", &["experimental", "style"]),
    ("todoCommentWithoutDetail", &["experimental", "opinionated", "style"]),
    ("tooManyResultsChecker", &["experimental", "opinionated", "style"]),
    ("truncateCmp", &["diagnostic", "experimental"]),
    ("typeAssertChain", &["experimental", "style"]),
    ("typeDefFirst", &["experimental", "style"]),
    ("typeSwitchVar", &["style"]),
    ("typeUnparen", &["opinionated", "style"]),
    ("uncheckedInlineErr", &["diagnostic", "experimental"]),
    ("underef", &["style"]),
    ("unlabelStmt", &["experimental", "style"]),
    ("unlambda", &["style"]),
    ("unnamedResult", &["experimental", "opinionated", "style"]),
    ("unnecessaryBlock", &["experimental", "opinionated", "style"]),
    ("unnecessaryDefer", &["diagnostic", "experimental"]),
    ("unslice", &["style"]),
    ("valSwap", &["style"]),
    ("weakCond", &["diagnostic", "experimental"]),
    ("whyNoLint", &["experimental", "style"]),
    ("wrapperFunc", &["style"]),
    ("yodaStyleExpr", &["experimental", "style"]),
    ("zeroByteRepeat", &["performance"]),
];

fn check_tags(name: &str) -> &'static [&'static str] {
    CHECK_TAGS
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(&[][..], |(_, tags)| *tags)
}

/// `isEnabledByDefaultGoCriticChecker`: everything that carries none of the
/// four opt-in tags. This is the definition [`DEFAULT_CHECKS`] spells out, and
/// `gocritic_default_checks_are_exactly_the_untagged_ones` holds the two
/// together.
fn is_enabled_by_default(name: &str) -> bool {
    !check_tags(name)
        .iter()
        .any(|t| matches!(*t, "experimental" | "opinionated" | "performance" | "security"))
}

/// Port of golangci-lint's `settingsWrapper.inferEnabledChecks`.
///
/// The five steps are applied in this order and the order is the semantics:
///
/// 1. the base set — empty under `disable-all`, everything under `enable-all`,
///    otherwise the default-by-tag set;
/// 2. `enabled-tags` **adds** every checker carrying the tag. It is a union,
///    not a filter: `enabled-tags: [performance]` keeps the whole default set
///    and adds the performance checkers on top. Reading it as "only these
///    tags" empties the result, because no default-on checker carries an
///    opt-in tag by construction;
/// 3. `enabled-checks` adds by name;
/// 4. `disabled-tags` removes by tag;
/// 5. `disabled-checks` removes by name.
///
/// Because 4 and 5 come after 2 and 3, a checker named in `enabled-checks`
/// whose tag is in `disabled-tags` ends up **off**.
fn enabled_set(opts: &GocriticOptions) -> CheckSet {
    let mut set: CheckSet = if opts.disable_all {
        CheckSet::default()
    } else if opts.enable_all {
        implemented_checks().map(|s| s.to_string()).collect()
    } else {
        implemented_checks()
            .filter(|n| is_enabled_by_default(n))
            .map(|s| s.to_string())
            .collect()
    };

    let enabled_tags: HashSet<String> = opts
        .enabled_tags
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    if !enabled_tags.is_empty() {
        for name in implemented_checks() {
            if check_tags(name).iter().any(|t| enabled_tags.contains(*t)) {
                set.insert(name.to_string());
            }
        }
    }

    for name in &opts.enabled_checks {
        set.insert(name.clone());
    }

    let disabled_tags: HashSet<String> = opts
        .disabled_tags
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    if !disabled_tags.is_empty() {
        set.retain(|name| !check_tags(name).iter().any(|t| disabled_tags.contains(*t)));
    }

    for name in &opts.disabled_checks {
        set.remove(name);
    }

    // Only keep implemented names (unknown / deferred names are ignored).
    set.retain(|n| is_implemented(n));
    set
}

/// The enabled-checks set. `run` asks it by name for every walked node and
/// every checker (87 call sites), so it uses FxHash rather than SipHash
/// (PERF_TASKS_V9 V9-16). It is only ever probed with `contains`, never
/// iterated, so the hasher cannot change which checks run or their order.
type CheckSet = rustc_hash::FxHashSet<String>;

fn enabled(set: &CheckSet, name: &str) -> bool {
    set.contains(name)
}

/// Render `expr` the way go-critic embeds nodes in its warnings.
///
/// Upstream messages interpolate AST nodes through `astfmt`, which is
/// `go/printer` over the real `token.FileSet`; the ruleguard rules spell the
/// same thing `$$` (whole match) or `$x` (a captured operand). [`expr_text`] is
/// a hand-rolled approximation that renders `f(a, b)` as `f(...)` and puts
/// blanks around every binary operator, so any message that embeds a node must
/// go through here instead to stay byte-identical with upstream.
use guff_analysis::code::{node_text, stmt_text as node_text_stmt};

/// `astfmt.Sprint`, the package-level function: go/printer over an **empty**
/// `FileSet`, so no line break of the source survives. Only `exitAfterDefer`
/// uses it; every `ctx.Warn` goes through the printer bound to the file set.
fn unlined_text(node: PrintNode<'_>) -> Option<String> {
    print_node(&FileSet::new(), node)
}

/// A comparison of two operands as `ctx.Warn` prints it: `%s` of the whole
/// binary expression.
fn binary_text(pass: &Pass<'_>, bin: &BinaryExpr) -> Option<String> {
    node_text(pass, &Expr::BinaryExpr(bin.clone()))
}

/// [`node_text`] for a call the checker only holds as a `&CallExpr`. This is
/// what the ruleguard rules spell `$$` when the matched pattern is a call.
fn call_text(pass: &Pass<'_>, call: &CallExpr) -> Option<String> {
    rule_text(pass, &Expr::CallExpr(call.clone()))
}

/// ruleguard's `nodeText` (`ruleguard/runner.go`): `src[n.Pos():n.End()]` —
/// the bytes **as written**, with `go/printer` only as a fallback when the
/// offsets fall outside the file.
///
/// Every `Report("… $x …")` template in `checkers/rules/rules.go` is rendered
/// this way, so a gocritic message carrying a captured node has to quote the
/// source rather than re-print it. guff printed `cookiePath + "/"` where the
/// file says `cookiePath+"/"` (photoprism
/// `internal/auth/oidc/redirect_url_test.go:47`), which reads as one finding
/// on each side instead of a match.
///
/// The hand-written checkers are *not* this: they use `astfmt`, which is
/// `go/printer`. Only the ruleguard templates quote source.
fn rule_text(pass: &Pass<'_>, e: &Expr) -> Option<String> {
    source_between(pass, e.pos(), e.end()).or_else(|| node_text(pass, e))
}

/// A `$x` (or `$$`) of a ruleguard **message**: [`rule_text`] cut by
/// [`ruleguard_truncate`]. `renderMessage` truncates every capture it
/// interpolates into `Report(…)`; `Suggest(…)` text is never cut, so fix text
/// goes through [`rule_text`] directly.
fn rule_msg(pass: &Pass<'_>, e: &Expr) -> Option<String> {
    rule_text(pass, e).map(|t| ruleguard_truncate(&t))
}

/// A capture rendered both ways: `.0` for the message (cut to `<...>`), `.1`
/// for the `Suggest` fix text (never cut).
fn rule_pair(pass: &Pass<'_>, e: &Expr) -> Option<(String, String)> {
    let full = rule_text(pass, e)?;
    Some((ruleguard_truncate(&full), full))
}

/// [`rule_msg`] for a `$$` that is a statement (or a run of statements): the
/// source bytes of `[pos, end)`, cut to `<...>`, with `go/printer` as the
/// fallback the way [`rule_text`] has it.
fn rule_msg_stmt(pass: &Pass<'_>, stmt: &Stmt) -> Option<String> {
    source_between(pass, stmt.pos(), stmt.end())
        .or_else(|| node_text_stmt(pass, stmt))
        .map(|t| ruleguard_truncate(&t))
}

/// ruleguard's `nodeText` (`ruleguard/runner.go`): the bytes in `[pos, end)`
/// by their **unadjusted** file offsets, out of the source ruleguard holds for
/// the file. That source is `os.ReadFile` of the file's name as
/// `Fset.Position(f.Pos())` reports it — `//line`-adjusted — so a file whose
/// `package` clause sits under `//line other.go:1` is read from `other.go`
/// (cgo's cooked files name the original source), and a `//line` further down
/// changes nothing: the offsets are the real ones. Both ends must lie strictly
/// inside the source (`to < len(src)`), otherwise upstream falls back to
/// `go/printer` and so does every caller here (`None`).
fn source_between(pass: &Pass<'_>, pos: Pos, end: Pos) -> Option<String> {
    let fset = pass.fset();
    let (start, end) = (fset.position_for(pos, false), fset.position_for(end, false));
    if start.filename != end.filename || end.offset < start.offset {
        return None;
    }
    let (i, f) = pass
        .files()
        .iter()
        .enumerate()
        .find(|(_, f)| fset.position_for(f.pos(), false).filename == start.filename)?;
    let named = fset.position(f.pos()).filename;
    let owned;
    let src: &[u8] = if named == start.filename {
        // `source_bytes` is populated by the real loader; the unit-test
        // harness type-checks from paths, so fall back to the file the way
        // `scan_comments` does rather than silently re-printing there.
        match pass.pkg().source_bytes(i) {
            Some(b) => b,
            None => {
                owned = std::fs::read(pass.pkg().compiled_go_files.get(i)?).ok()?;
                &owned
            }
        }
    } else {
        owned = std::fs::read(&named).unwrap_or_default();
        &owned
    };
    let (from, to) = (start.offset as usize, end.offset as usize);
    if from >= src.len() || to >= src.len() {
        return None;
    }
    std::str::from_utf8(&src[from..to]).ok().map(str::to_string)
}

fn expr_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Ident(id) => Some(id.name.clone()),
        Expr::BasicLit(lit) => Some(lit.value.clone()),
        Expr::SelectorExpr(sel) => {
            let x = expr_text(&sel.x)?;
            Some(format!("{x}.{}", sel.sel.name))
        }
        Expr::StarExpr(s) => {
            let x = expr_text(&s.x)?;
            Some(format!("*{x}"))
        }
        Expr::ParenExpr(p) => expr_text(&p.x).map(|inner| format!("({inner})")),
        Expr::IndexExpr(ix) => {
            let x = expr_text(&ix.x)?;
            let index = expr_text(&ix.index)?;
            Some(format!("{x}[{index}]"))
        }
        Expr::CallExpr(call) => {
            let fun = expr_text(&call.fun)?;
            let args: Option<Vec<_>> = call.args.iter().map(expr_text).collect();
            let args = args?;
            Some(format!("{fun}({})", args.join(", ")))
        }
        Expr::UnaryExpr(u) if u.op == Token::NOT => {
            let x = expr_text(&u.x)?;
            Some(format!("!{x}"))
        }
        Expr::UnaryExpr(u) if u.op == Token::AND => {
            let x = expr_text(&u.x)?;
            Some(format!("&{x}"))
        }
        Expr::UnaryExpr(u) if u.op == Token::MUL => {
            let x = expr_text(&u.x)?;
            Some(format!("*{x}"))
        }
        Expr::UnaryExpr(u) if u.op == Token::SUB => {
            let x = expr_text(&u.x)?;
            Some(format!("-{x}"))
        }
        Expr::BinaryExpr(b) => {
            let x = expr_text(&b.x)?;
            let y = expr_text(&b.y)?;
            Some(format!("{x} {} {y}", b.op.as_str()))
        }
        Expr::TypeAssertExpr(a) => {
            let x = expr_text(&a.x)?;
            match &a.ty {
                Some(t) => {
                    let ty = expr_text(t)?;
                    Some(format!("{x}.({ty})"))
                }
                None => Some(format!("{x}.(type)")),
            }
        }
        Expr::FuncLit(_) => None,
        _ => None,
    }
}

/// Structural equality after go-toolsmith's `astequal.Expr` (no String alloc).
///
/// Function literals (which would need a statement comparator) and any variant
/// without an arm yield `false`. `StarExpr` and `UnaryExpr(MUL)` compare equal,
/// inherited from when this followed [`expr_text`], which prints them alike.
fn exprs_equal(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Ident(x), Expr::Ident(y)) => x.name == y.name,
        (Expr::BasicLit(x), Expr::BasicLit(y)) => x.value == y.value,
        (Expr::SelectorExpr(x), Expr::SelectorExpr(y)) => {
            x.sel.name == y.sel.name && exprs_equal(&x.x, &y.x)
        }
        (Expr::StarExpr(x), Expr::StarExpr(y)) => exprs_equal(&x.x, &y.x),
        (Expr::StarExpr(x), Expr::UnaryExpr(y)) if y.op == Token::MUL => exprs_equal(&x.x, &y.x),
        (Expr::UnaryExpr(x), Expr::StarExpr(y)) if x.op == Token::MUL => exprs_equal(&x.x, &y.x),
        (Expr::ParenExpr(x), Expr::ParenExpr(y)) => exprs_equal(&x.x, &y.x),
        (Expr::IndexExpr(x), Expr::IndexExpr(y)) => {
            exprs_equal(&x.x, &y.x) && exprs_equal(&x.index, &y.index)
        }
        (Expr::CallExpr(x), Expr::CallExpr(y)) => {
            exprs_equal(&x.fun, &y.fun)
                && x.ellipsis.is_valid() == y.ellipsis.is_valid()
                && x.args.len() == y.args.len()
                && x.args
                    .iter()
                    .zip(y.args.iter())
                    .all(|(a, b)| exprs_equal(a, b))
        }
        // `astUnaryExprEq` compares the operator and the operand, and nothing
        // else: an operator whitelist here made `+a == +a` and `^a == ^a`
        // unequal, so `dupSubExpr` stayed quiet on both.
        (Expr::UnaryExpr(x), Expr::UnaryExpr(y)) => x.op == y.op && exprs_equal(&x.x, &y.x),
        (Expr::BinaryExpr(x), Expr::BinaryExpr(y)) => {
            x.op == y.op && exprs_equal(&x.x, &y.x) && exprs_equal(&x.y, &y.y)
        }
        (Expr::TypeAssertExpr(x), Expr::TypeAssertExpr(y)) => {
            exprs_equal(&x.x, &y.x)
                && match (&x.ty, &y.ty) {
                    (None, None) => true,
                    (Some(tx), Some(ty)) => exprs_equal(tx, ty),
                    _ => false,
                }
        }
        (Expr::CompositeLit(x), Expr::CompositeLit(y)) => {
            opt_exprs_equal(x.ty.as_deref(), y.ty.as_deref()) && expr_slices_equal(&x.elts, &y.elts)
        }
        (Expr::KeyValueExpr(x), Expr::KeyValueExpr(y)) => {
            exprs_equal(&x.key, &y.key) && exprs_equal(&x.value, &y.value)
        }
        (Expr::SliceExpr(x), Expr::SliceExpr(y)) => {
            exprs_equal(&x.x, &y.x)
                && opt_exprs_equal(x.low.as_deref(), y.low.as_deref())
                && opt_exprs_equal(x.high.as_deref(), y.high.as_deref())
                && opt_exprs_equal(x.max.as_deref(), y.max.as_deref())
        }
        (Expr::IndexListExpr(x), Expr::IndexListExpr(y)) => {
            exprs_equal(&x.x, &y.x) && expr_slices_equal(&x.indices, &y.indices)
        }
        (Expr::Ellipsis(x), Expr::Ellipsis(y)) => {
            opt_exprs_equal(x.elt.as_deref(), y.elt.as_deref())
        }
        (Expr::ArrayType(x), Expr::ArrayType(y)) => {
            opt_exprs_equal(x.len.as_deref(), y.len.as_deref()) && exprs_equal(&x.elt, &y.elt)
        }
        (Expr::MapType(x), Expr::MapType(y)) => {
            exprs_equal(&x.key, &y.key) && exprs_equal(&x.value, &y.value)
        }
        (Expr::ChanType(x), Expr::ChanType(y)) => {
            x.dir == y.dir && exprs_equal(&x.value, &y.value)
        }
        // `astFuncTypeEq` / `astStructTypeEq` / `astInterfaceTypeEq` compare
        // field lists: `paramTypeCombine` merges `f, g func(int) error` and
        // `a, b struct{ X int }` on exactly this.
        (Expr::FuncType(x), Expr::FuncType(y)) => func_types_equal(x, y),
        (Expr::StructType(x), Expr::StructType(y)) => field_lists_equal(&x.fields, &y.fields),
        (Expr::InterfaceType(x), Expr::InterfaceType(y)) => {
            field_lists_equal(&x.methods, &y.methods)
        }
        // `astFuncLitEq` also compares a whole `BlockStmt`; guff has no
        // statement comparator here, so a literal stays unequal — the
        // conservative side.
        _ => false,
    }
}

/// `astExprEq` with `x == nil || y == nil { return x == y }` in front: two
/// absent sub-expressions are equal, one absent one is not.
fn opt_exprs_equal(a: Option<&Expr>, b: Option<&Expr>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => exprs_equal(x, y),
        _ => false,
    }
}

/// `astFuncTypeEq`: params, results and type parameters.
fn func_types_equal(x: &FuncType, y: &FuncType) -> bool {
    opt_field_lists_equal(x.params.as_ref(), y.params.as_ref())
        && opt_field_lists_equal(x.results.as_ref(), y.results.as_ref())
        && opt_field_lists_equal(x.type_params.as_ref(), y.type_params.as_ref())
}

/// `astFieldListEq` with the nil check in front.
fn opt_field_lists_equal(x: Option<&FieldList>, y: Option<&FieldList>) -> bool {
    match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => field_lists_equal(x, y),
        _ => false,
    }
}

/// `astFieldListEq` → `astFieldSliceEq` → `astFieldEq`: names and type; the
/// tag is not compared (astequal v1.2.0).
fn field_lists_equal(x: &FieldList, y: &FieldList) -> bool {
    x.list.len() == y.list.len()
        && x.list.iter().zip(y.list.iter()).all(|(a, b)| {
            a.names.len() == b.names.len()
                && a.names.iter().zip(b.names.iter()).all(|(m, n)| m.name == n.name)
                && opt_exprs_equal(a.ty.as_ref(), b.ty.as_ref())
        })
}

/// `astExprSliceEq`.
fn expr_slices_equal(a: &[Expr], b: &[Expr]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| exprs_equal(x, y))
}

fn is_true_lit(expr: &Expr) -> bool {
    match expr {
        Expr::Ident(id) => id.name == "true",
        Expr::BasicLit(lit) => lit.value == "true",
        _ => false,
    }
}

fn is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// Remap a re-parse-relative edit into the analysis `FileSet`.
///
/// The comment checkers read a `PARSE_COMMENTS` re-parse with its own
/// `FileSet`, and only the message position was being carried across. An edit
/// left in the other space points at an arbitrary offset in this one: here it
/// fell outside the file and was dropped, which is why `commentFormatting`
/// reported and rewrote nothing. On a longer file it would have written to the
/// wrong place instead. `compat/fix` is what surfaced it.
fn remap_edit(
    pass: &Pass<'_>,
    file_pos: Pos,
    re_fset: &FileSet,
    edit: Option<TextEdit>,
) -> Option<TextEdit> {
    let e = edit?;
    let pos = code::remap_reparsed_pos(pass.fset(), file_pos, re_fset, Pos(e.pos as i64))?;
    let end = code::remap_reparsed_pos(pass.fset(), file_pos, re_fset, Pos(e.end as i64))?;
    Some(TextEdit {
        pos: pos.0 as u32,
        end: end.0 as u32,
        new_text: e.new_text,
        empty_non_nil: e.empty_non_nil,
    })
}

/// A pending finding: position, message, and the fix when the checker has one.
///
/// go-critic carries a suggestion on the warning itself (`warn.Suggestion`,
/// a `From`/`To`/`Replacement` triple) and golangci maps it straight to a
/// `TextEdit`, so the fix travels with the message here for the same reason.
type Pending = Vec<(u32, String, Option<TextEdit>)>;

/// Emit a finding. golangci-lint's gocritic wrapper renders every warning as
/// `fmt.Sprintf("%s: %s", checkerName, warning)`, so the checker name is part
/// of the message the user — and any `exclusions.rules` regex — sees.
fn report(pending: &mut Pending, pos: u32, checker: &str, msg: impl Into<String>) {
    pending.push((pos, format!("{checker}: {}", msg.into()), None));
}

/// [`report`], with the replacement go-critic attaches as `warn.Suggestion`.
fn report_fix(
    pending: &mut Pending,
    pos: u32,
    checker: &str,
    msg: impl Into<String>,
    from: u32,
    to: u32,
    replacement: impl Into<String>,
) {
    pending.push((
        pos,
        format!("{checker}: {}", msg.into()),
        Some(TextEdit {
            pos: from,
            end: to,
            new_text: replacement.into(),
            empty_non_nil: false,
        }),
    ));
}

/// The checker name [`report`] prefixed onto a pending message.
fn checker_of(msg: &str) -> &str {
    msg.split_once(": ").map_or(msg, |(name, _)| name)
}

/// Position of an assignment *statement*, for checkers that warn on the whole
/// statement rather than on one of its operands.
///
/// go-critic passes an `ast.Node` to `ctx.Warn`, and `ast.AssignStmt.Pos()` is
/// the first LHS operand — not the `=` / `:=` token. Reporting `tok_pos` lands
/// a few columns to the right of upstream, which the finding-set gates never
/// saw because their key ignores columns (COMPAT-HARDENING §1).
fn assign_pos(assign: &AssignStmt) -> u32 {
    assign
        .lhs
        .first()
        .map(|e| e.pos())
        .unwrap_or(assign.tok_pos)
        .0 as u32
}

fn check_elseif(stmt: &IfStmt, skip_balanced: bool, pending: &mut Pending) {
    let Some(Stmt::BlockStmt(else_body)) = stmt.else_.as_deref() else {
        return;
    };
    if else_body.list.len() != 1 {
        return;
    }
    let Stmt::IfStmt(inner) = &else_body.list[0] else {
        return;
    };
    // `skipBalanced` (default true): skip when the then-body is a single if.
    if skip_balanced && stmt.body.list.len() == 1 && matches!(stmt.body.list[0], Stmt::IfStmt(_)) {
        return;
    }
    if inner.else_.is_some() || inner.init.is_some() {
        return;
    }
    report(
        pending,
        else_body.lbrace.0 as u32,
        "elseif",
        "can replace 'else {if cond {}}' with 'else if cond {}'",
    );
}

fn case_has_break(body: &[Stmt]) -> bool {
    fn walk(stmts: &[Stmt], nested: bool) -> bool {
        for s in stmts {
            match s {
                Stmt::BranchStmt(b) if b.tok == Token::BREAK && !nested => return true,
                Stmt::BlockStmt(b) => {
                    if walk(&b.list, nested) {
                        return true;
                    }
                }
                Stmt::IfStmt(i) => {
                    if walk(&i.body.list, nested) {
                        return true;
                    }
                    if let Some(e) = &i.else_ {
                        if walk(std::slice::from_ref(e.as_ref()), nested) {
                            return true;
                        }
                    }
                }
                Stmt::ForStmt(_)
                | Stmt::RangeStmt(_)
                | Stmt::SelectStmt(_)
                | Stmt::SwitchStmt(_)
                | Stmt::TypeSwitchStmt(_) => {
                    // Nested loops/switches own their breaks.
                }
                Stmt::CaseClause(cc) => {
                    if walk(&cc.body, nested) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
    walk(body, false)
}

fn check_single_case_switch_body(pos: u32, body: &BlockStmt, pending: &mut Pending) {
    if body.list.len() != 1 {
        return;
    }
    let Stmt::CaseClause(cc) = &body.list[0] else {
        return;
    };
    if case_has_break(&cc.body) {
        return;
    }
    if cc.list.is_empty() {
        report(
            pending,
            pos,
            "singleCaseSwitch",
            "found switch with default case only",
        );
    } else if cc.list.len() == 1 {
        report(
            pending,
            pos,
            "singleCaseSwitch",
            "should rewrite switch statement to if statement",
        );
    }
}

fn check_single_case_switch(stmt: &SwitchStmt, pending: &mut Pending) {
    check_single_case_switch_body(stmt.switch.0 as u32, &stmt.body, pending);
}

fn check_single_case_type_switch(stmt: &TypeSwitchStmt, pending: &mut Pending) {
    check_single_case_switch_body(stmt.switch.0 as u32, &stmt.body, pending);
}

fn check_default_case_order(stmt: &SwitchStmt, pending: &mut Pending) {
    let n = stmt.body.list.len();
    for (i, s) in stmt.body.list.iter().enumerate() {
        let Stmt::CaseClause(cc) = s else {
            continue;
        };
        if cc.list.is_empty() && i != 0 && i + 1 != n {
            report(
                pending,
                cc.case.0 as u32,
                "defaultCaseOrder",
                "consider to make `default` case as first or as last case",
            );
        }
    }
}

fn check_switch_true(pass: &Pass<'_>, stmt: &SwitchStmt, pending: &mut Pending) {
    let Some(tag) = &stmt.tag else {
        return;
    };
    if !is_true_lit(tag) {
        return;
    }
    if let Some(init) = &stmt.init {
        // `switch $x; true { $*_ }`: `$x` is the init statement as written.
        let x = rule_msg_stmt(pass, init).unwrap_or_else(|| "$x".into());
        report(
            pending,
            stmt.switch.0 as u32,
            "switchTrue",
            format!("replace 'switch {x}; true {{}}' with 'switch {x}; {{}}'"),
        );
    } else {
        report(
            pending,
            stmt.switch.0 as u32,
            "switchTrue",
            "replace 'switch true {}' with 'switch {}'",
        );
    }
}

fn check_sloppy_len(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    let Expr::CallExpr(call) = bin.x.as_ref() else {
        return;
    };
    let fun_name = match call.fun.as_ref() {
        Expr::Ident(id) => id.name.as_str(),
        _ => return,
    };
    if fun_name != "len" || call.args.len() != 1 || call.ellipsis.is_valid() {
        return;
    }
    // `$$` is the comparison as written and `$x` the argument as written,
    // each cut to `<...>`; gogrep compares the `0` by value (`0x0` matches).
    if !gogrep_int_lit(&bin.y, 0) {
        return;
    }
    let pos = bin.x.pos().0 as u32;
    let whole = || rule_msg(pass, &Expr::BinaryExpr(bin.clone())).unwrap_or_default();
    match bin.op {
        Token::GEQ => report(pending, pos, "sloppyLen", format!("{} is always true", whole())),
        Token::LSS => report(pending, pos, "sloppyLen", format!("{} is always false", whole())),
        Token::LEQ => {
            let arg = rule_msg(pass, &call.args[0]).unwrap_or_default();
            report(pending, pos, "sloppyLen", format!("{} can be len({arg}) == 0", whole()));
        }
        _ => {}
    }
}

fn is_int_lit(expr: &Expr, want: i64) -> bool {
    match expr {
        Expr::BasicLit(lit) => lit.value.parse::<i64>().ok() == Some(want),
        Expr::UnaryExpr(u) if u.op == Token::SUB => {
            if let Expr::BasicLit(lit) = u.x.as_ref() {
                lit.value.parse::<i64>().ok().map(|v| -v) == Some(want)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn check_unslice(pass: &Pass<'_>, slice: &SliceExpr, pending: &mut Pending) {
    if slice.low.is_some() || slice.high.is_some() || slice.max.is_some() || slice.slice3 {
        return;
    }
    // `Where(m["s"].Type.Is(`string`) || m["s"].Type.Is(`[]$_`))`: a string
    // or an unnamed slice type. Arrays and named slices do not match. guff
    // had only the slice half and dropped every `s[:]` on a string.
    if !is_string_typed(pass, &slice.x) && !is_unnamed_slice(pass, &slice.x) {
        return;
    }
    // `Report("could simplify $$ to $s")` and `Suggest("$s")`: the whole
    // slice expression goes and the operand's text, as written, replaces it.
    let Some((x_m, x)) = rule_pair(pass, &slice.x) else {
        return;
    };
    let Some(whole) = rule_msg(pass, &Expr::SliceExpr(slice.clone())) else {
        return;
    };
    report_fix(
        pending,
        slice.x.pos().0 as u32,
        "unslice",
        format!("could simplify {whole} to {x_m}"),
        slice.x.pos().0 as u32,
        (slice.rbrack.0 + 1) as u32,
        x,
    );
}

fn check_new_deref(pass: &Pass<'_>, star: &StarExpr, pending: &mut Pending) {
    let Expr::CallExpr(call) = star.x.as_ref() else {
        return;
    };
    let Expr::Ident(fun) = call.fun.as_ref() else {
        return;
    };
    if fun.name != "new" || call.args.len() != 1 {
        return;
    }
    // The message embeds two rendered nodes, so both go through `go/printer`:
    // `expr_text` cannot render `[]int`, `map[string]int` or `struct{ B int }`
    // at all and used to drop those findings on the floor.
    //
    // The two nodes are *not* the same one. Upstream warns on `expr` — the whole
    // `*new(T)` as written — while computing the suggestion from
    // `astutil.Unparen(call.Args[0])`. So `*new((int))` renders with its
    // parentheses on the left of the message and yields `0` on the right.
    let type_expr = unparen(&call.args[0]);
    let Some(arg) = node_text(pass, type_expr) else {
        return;
    };
    let Some(cause) = node_text(pass, &Expr::StarExpr(star.clone())) else {
        return;
    };
    let Some(typ) = type_of(pass, &call.args[0]) else {
        return;
    };
    let Some(suggestion) = zero_value_of(pass, type_expr, &arg, typ) else {
        return;
    };
    report(
        pending,
        star.star.0 as u32,
        "newDeref",
        format!("replace `{cause}` with `{suggestion}`"),
    );
}

/// Rendering of a `go/printer` conversion `T(v)`: the printer prints a call's
/// `Fun` at `HighestPrec`, and a `*ast.StarExpr` at that precedence takes
/// parentheses — so a pointer type reads `(*T)(nil)`, never `*T(nil)`.
fn conversion_text(type_expr: &Expr, typ_text: &str, value: &str) -> String {
    if matches!(type_expr, Expr::StarExpr(_)) {
        format!("({typ_text})({value})")
    } else {
        format!("{typ_text}({value})")
    }
}

/// Port of go-critic's `lintutil.ZeroValueOf`, rendered as source text.
///
/// Upstream builds the suggestion as an AST *around the type expression the
/// call was written with*, so `[]int` becomes `[]int(nil)` and a named integer
/// becomes `MyInt(0)`; a bare `0` or a `MyInt{}` is only right for the four
/// types whose zero literal needs no conversion (`bool`, `int`, `float64`,
/// `string`). `None` means upstream emits nothing at all: channels, funcs and
/// type parameters have no zero-value expression to suggest.
fn zero_value_of(
    pass: &Pass<'_>,
    type_expr: &Expr,
    typ_text: &str,
    typ: TypeId,
) -> Option<String> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let types = &artifacts.types;
    // `*new(T)` where T is a type parameter: upstream returns before asking for
    // a zero value at all (go-critic #1272).
    if matches!(types.get(typ), TypeData::TypeParam(_)) {
        return None;
    }
    let under = typ.underlying(types);
    match types.get(under) {
        TypeData::Basic(_) => {
            let info = basic_info(types, under);
            let lit = if info.contains(IS_INTEGER) {
                Some("0")
            } else if info.contains(IS_FLOAT) {
                Some("0.0")
            } else if info.contains(IS_STRING) {
                Some("\"\"")
            } else if info.contains(IS_BOOLEAN) {
                Some("false")
            } else {
                // Complex and `unsafe.Pointer` reach `ZeroValueOf` with `zv`
                // still nil, and upstream wraps that nil in a `*ast.CallExpr`
                // anyway. The finding is emitted; only its rendering blows up,
                // and `fmt` catches the nil-pointer panic and writes the text
                // below in place of the suggestion. Measured against
                // golangci-lint 2.12.2 — dropping the finding instead would be
                // a recall loss, so guff reproduces the string verbatim.
                None
            };
            let Some(lit) = lit else {
                return Some(
                    "%!s(PANIC=String method: runtime error: invalid memory address or nil pointer dereference)"
                        .to_string(),
                );
            };
            // `isDefaultLiteralType` looks at the *declared* type, not the
            // underlying one, so a named `type MyInt int` takes the conversion
            // branch even though its underlying basic is `int`.
            if is_default_literal_type(pass, typ) {
                Some(lit.to_string())
            } else {
                Some(conversion_text(type_expr, typ_text, lit))
            }
        }
        TypeData::Slice(_) | TypeData::Map(_) | TypeData::Pointer(_) | TypeData::Interface(_) => {
            Some(conversion_text(type_expr, typ_text, "nil"))
        }
        TypeData::Array(_) | TypeData::Struct(_) => Some(format!("{typ_text}{{}}")),
        _ => None,
    }
}

fn is_default_literal_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    if !matches!(artifacts.types.get(typ), TypeData::Basic(_)) {
        return false;
    }
    matches!(
        basic_kind(&artifacts.types, typ),
        BasicKind::Bool | BasicKind::Int | BasicKind::Float64 | BasicKind::String
    )
}

fn check_append_assign(pass: &Pass<'_>, assign: &AssignStmt, pending: &mut Pending) {
    if assign.tok != Some(Token::ASSIGN) && assign.tok != Some(Token::DEFINE) {
        return;
    }
    if assign.lhs.len() != assign.rhs.len() {
        return;
    }
    for (lhs, rhs) in assign.lhs.iter().zip(assign.rhs.iter()) {
        let Expr::CallExpr(call) = rhs else {
            continue;
        };
        let is_append = match call.fun.as_ref() {
            Expr::Ident(id) => id.name == "append",
            _ => false,
        };
        if !is_append || call.args.is_empty() {
            continue;
        }
        if let Expr::Ident(id) = lhs {
            if id.name == "_" {
                continue;
            }
        }
        // xs = append(ys, xs...) idiom
        if call.ellipsis.is_valid() {
            let ok = call.args[1..].iter().any(|arg| {
                let y = match arg {
                    Expr::SliceExpr(s) => s.x.as_ref(),
                    other => other,
                };
                exprs_equal(lhs, y)
            });
            if ok {
                continue;
            }
        }
        if matches!(lhs, Expr::IndexExpr(_)) && !matches!(&call.args[0], Expr::IndexExpr(_)) {
            continue;
        }
        // Upstream go-critic only compares when the append base is an Ident,
        // SelectorExpr, IndexExpr, or SliceExpr — not CompositeLit / CallExpr
        // (e.g. `options := append([]string{""}, …)` is intentional).
        // `matchSlices` compares against `ast.Unparen(y)`, so the parentheses
        // in `*s = append((*s)[:i], (*s)[i+1:]...)` — the standard "delete
        // element i" idiom, and how scaleway-cli writes it — do not make the
        // two sides differ. guff compared the parenthesized form and reported.
        match &call.args[0] {
            Expr::SliceExpr(s) => {
                // "Arrays are frequently used as scratch storages": a slice
                // *of an array* is never the same object as the destination,
                // so comparing them can only ever produce a false positive.
                // `var buf [8]byte; x := append(buf[:0], …)` is the shape, and
                // it is written on purpose to keep the backing store on the
                // stack — connect-go, fiber (twice) and Go's own standard
                // library all do it. This exception is the whole reason
                // upstream's checker needs type information at all.
                if is_array_typed(pass, s.x.as_ref()) {
                    continue;
                }
                if !exprs_equal(lhs, unparen(s.x.as_ref())) {
                    report(
                        pending,
                        call.fun.pos().0 as u32,
                        "appendAssign",
                        "append result not assigned to the same slice",
                    );
                }
            }
            Expr::IndexExpr(_) | Expr::Ident(_) | Expr::SelectorExpr(_) => {
                if !exprs_equal(lhs, unparen(&call.args[0])) {
                    report(
                        pending,
                        call.fun.pos().0 as u32,
                        "appendAssign",
                        "append result not assigned to the same slice",
                    );
                }
            }
            _ => {}
        }
    }
}

fn check_dup_case_switch(pass: &Pass<'_>, stmt: &SwitchStmt, pending: &mut Pending) {
    let mut seen = HashSet::new();
    for s in &stmt.body.list {
        let Stmt::CaseClause(cc) = s else {
            continue;
        };
        for x in &cc.list {
            let Some(text) = expr_text(x) else {
                continue;
            };
            if !seen.insert(text.clone()) {
                let text = node_text(pass, x).unwrap_or(text);
                report(
                    pending,
                    x.pos().0 as u32,
                    "dupCase",
                    format!("'case {text}' is duplicated"),
                );
            }
        }
    }
}

fn check_capt_local_fields(fields: &Option<FieldList>, pending: &mut Pending) {
    let Some(fl) = fields else {
        return;
    };
    for field in &fl.list {
        for name in &field.names {
            check_capt_local_name(name, pending);
        }
    }
}

/// Port of `captLocal` over upstream's `localDefWalker`.
///
/// The walker's signature step names params, results *and the receiver*, all
/// as `NameParam`, so `paramsOnly` (default true) still checks the receiver.
/// It skips a function without a body (`EnterFunc`).
///
/// With `paramsOnly: false` the body's definitions are checked too, with the
/// walker's own reach: `:=` and `var` / `const` specs, and nothing below them —
/// `ast.Inspect` returns false at both, so a function literal on the right of
/// `:=` is not entered. Function-literal parameters, range keys and values,
/// and type-switch bindings are never local defs at all.
fn check_capt_local(pass: &Pass<'_>, func: &FuncDecl, params_only: bool, pending: &mut Pending) {
    let Some(body) = &func.body else {
        return;
    };
    check_capt_local_fields(&func.ty.params, pending);
    check_capt_local_fields(&func.ty.results, pending);
    if let Some(recv) = func.recv.as_ref().and_then(|r| r.list.first()) {
        if let Some(name) = recv.names.first() {
            check_capt_local_name(name, pending);
        }
    }
    if params_only {
        return;
    }
    let defs = pass.types_info().map(|info| &info.defs);
    walk::inspect(NodeRef::BlockStmt(body), |n| match n {
        Some(NodeRef::AssignStmt(a)) => {
            if a.tok == Some(Token::DEFINE) {
                for lhs in &a.lhs {
                    let Expr::Ident(id) = lhs else {
                        continue;
                    };
                    // `w.info.Defs[id] == nil`: a name `:=` re-assigns is not
                    // a definition.
                    if defs.and_then(|d| d.get(&id.id)).copied().flatten().is_some() {
                        check_capt_local_name(id, pending);
                    }
                }
            }
            false
        }
        Some(NodeRef::GenDecl(g)) => {
            for spec in &g.specs {
                // Upstream `return false`s out of the whole decl at the first
                // spec that is not a value spec.
                let Spec::ValueSpec(vs) = spec else {
                    return false;
                };
                for id in &vs.names {
                    check_capt_local_name(id, pending);
                }
            }
            false
        }
        _ => true,
    });
}

fn check_capt_local_name(name: &Ident, pending: &mut Pending) {
    if is_exported(&name.name) {
        report(
            pending,
            name.pos().0 as u32,
            "captLocal",
            format!("`{}' should not be capitalized", name.name),
        );
    }
}

fn call_qualified_name(call: &CallExpr) -> Option<String> {
    expr_text(&call.fun)
}

/// `code::call_name(pass, &call.fun).or_else(|| call_qualified_name(call))`,
/// rendered at most once per call.
///
/// Every `CallExpr` checker opens with that name, and with the default checker
/// set five of them run on every call in the package: each built (and dropped)
/// its own copy of the same string (PERF_TASKS_V9 V9-100).
struct CallName<'c> {
    call: &'c CallExpr,
    name: std::cell::OnceCell<Option<String>>,
}

impl<'c> CallName<'c> {
    fn new(call: &'c CallExpr) -> Self {
        CallName { call, name: std::cell::OnceCell::new() }
    }

    fn get(&self, pass: &Pass<'_>) -> Option<&str> {
        self.name
            .get_or_init(|| code::call_name(pass, &self.call.fun).or_else(|| call_qualified_name(self.call)))
            .as_deref()
    }
}

/// `exitAfterDefer`: a call that exits the process, reached after a `defer`
/// that will therefore not run.
///
/// Upstream is `astutil.Apply` over the whole function body — a *generic*
/// traversal, not a statement-kind switch — with three rules:
///
/// * **pre**: do not descend into a function literal, and do not descend into
///   an `else` branch once a `defer` has been seen (it may not be reached);
/// * **post**: a `DeferStmt` records itself as the pending defer;
/// * **post**: a `CallExpr` whose direct parent is *not* a `DeferStmt`
///   (upstream allows `defer os.Exit(…)`, go-critic #995) warns when a defer
///   is pending and its qualified name is one of the four exits.
///
/// guff walked statements by hand and enumerated the kinds it recursed into,
/// which silently missed every kind nobody had added yet: `select`, type
/// switches, labelled statements, and `go`. Measured against golangci-lint
/// 2.12.2, guff found 1 of 4 shapes. celestia-node's
/// `share/shwap/p2p/shrex/peers/manager.go` is a `log.Fatal` inside a `select`
/// inside a `for`, with two defers above it.
///
/// The traversal is post-order because the pending defer is *read* at call
/// nodes and *written* at defer nodes: in `defer f(os.Exit(1))` the inner call
/// is visited before the enclosing `defer` is recorded, and upstream's
/// direct-parent test would not have covered it.
fn check_exit_after_defer(pass: &Pass<'_>, func: &FuncDecl, pending: &mut Pending) {
    let Some(body) = &func.body else {
        return;
    };
    let mut st = ExitAfterDeferState {
        defer_label: None,
        done: false,
    };
    for stmt in &body.list {
        exit_after_defer_walk(
            pass,
            guff::walk::stmt_ref(stmt),
            /*parent_is_defer*/ false,
            &mut st,
            pending,
        );
        if st.done {
            break;
        }
    }
}

struct ExitAfterDeferState {
    /// The rendered text of the most recently seen `defer`, which the warning
    /// quotes. `None` until one is seen.
    defer_label: Option<String>,
    /// Upstream's `post` returns false after warning, which aborts the whole
    /// `astutil.Apply`: at most one finding per function.
    done: bool,
}

/// Upstream renders the whole `defer` statement, but collapses a function
/// literal to `func(…){...}(...)` so the warning stays on one line.
fn exit_after_defer_label(stmt: &Stmt, d: &DeferStmt) -> String {
    if let Expr::FuncLit(fl) = d.call.fun.as_ref() {
        let sig = unlined_text(PrintNode::Expr(&Expr::FuncType(Box::new(fl.ty.clone()))))
            .unwrap_or_else(|| "func()".into());
        return format!("defer {sig}{{...}}(...)");
    }
    unlined_text(PrintNode::Stmt(stmt)).unwrap_or_else(|| "defer ...".into())
}

fn exit_after_defer_walk(
    pass: &Pass<'_>,
    node: guff::walk::NodeRef<'_>,
    parent_is_defer: bool,
    st: &mut ExitAfterDeferState,
    pending: &mut Pending,
) {
    use guff::walk::NodeRef;
    if st.done {
        return;
    }
    // pre: never descend into a function literal.
    if matches!(node, NodeRef::FuncLit(_)) {
        return;
    }

    let node_is_defer = matches!(node, NodeRef::DeferStmt(_));

    // Children, in source order. `if` is the one kind that needs its edges
    // named: once a defer is pending, the `else` branch is not descended into
    // because control may never reach it.
    if let NodeRef::IfStmt(i) = node {
        if let Some(init) = &i.init {
            exit_after_defer_walk(pass, guff::walk::stmt_ref(init), false, st, pending);
        }
        exit_after_defer_walk(pass, guff::walk::expr_ref(&i.cond), false, st, pending);
        for stmt in &i.body.list {
            exit_after_defer_walk(pass, guff::walk::stmt_ref(stmt), false, st, pending);
        }
        if st.defer_label.is_none() {
            if let Some(e) = &i.else_ {
                exit_after_defer_walk(pass, guff::walk::stmt_ref(e), false, st, pending);
            }
        }
    } else {
        let mut children = Vec::new();
        guff::walk::for_each_child(node, |c| children.push(c));
        for c in children {
            exit_after_defer_walk(pass, c, node_is_defer, st, pending);
            if st.done {
                return;
            }
        }
    }

    // post
    match node {
        NodeRef::DeferStmt(d) => {
            let stmt = Stmt::DeferStmt(d.clone());
            st.defer_label = Some(exit_after_defer_label(&stmt, d));
        }
        NodeRef::CallExpr(call) => {
            // `defer os.Exit(…)` is allowed (go-critic #995).
            if parent_is_defer {
                return;
            }
            let Some(defer_label) = st.defer_label.as_ref() else {
                return;
            };
            let Some(name) = call_qualified_name(call) else {
                return;
            };
            if !matches!(
                name.as_str(),
                "os.Exit" | "log.Fatal" | "log.Fatalf" | "log.Fatalln"
            ) {
                return;
            }
            report(
                pending,
                call.fun.pos().0 as u32,
                "exitAfterDefer",
                format!(
                    "{} will exit, and `{defer_label}` will not run",
                    node_text(pass, &call.fun).unwrap_or(name)
                ),
            );
            st.done = true;
        }
        _ => {}
    }
}

/// upstream `countIfelseLen`, **including where it marks nodes visited**.
///
/// ```go
/// for {
///     if stmt.Init != nil {
///         return 0 // Give up
///     }
///     switch e := stmt.Else.(type) {
///     case *ast.IfStmt:
///         stmt = e; count++; c.visited[e] = true
/// ```
///
/// The marking happens *inside* the walk, after the `Init` test, so giving up
/// on a chain head leaves the rest of the chain unvisited — and the walker
/// then reaches the first `else if` on its own and counts from there.
///
/// guff marked every nested `else if` visited up front, before asking, so a
/// head with an init statement swallowed its whole chain. cometbft
/// `consensus/state.go` is that shape:
///
/// ```go
/// if voteErr, ok := err.(*types.ErrVoteConflictingVotes); ok {   // init: give up
/// } else if errors.Is(err, …) {                                  // upstream warns here
/// } else if errors.Is(err, …) {
/// } else {
/// }
/// ```
///
/// Upstream reports at the first `else if`; guff reported nothing, and what
/// surfaced was nolintlint calling the file's `//nolint: gocritic` unused.
fn count_if_else_len(stmt: &IfStmt, visited: &mut HashSet<u32>) -> i32 {
    let mut count = 0;
    let mut cur = stmt;
    loop {
        if cur.init.is_some() {
            return 0; // Give up — and mark nothing further.
        }
        match cur.else_.as_deref() {
            Some(Stmt::IfStmt(next)) => {
                count += 1;
                if next.id != 0 {
                    visited.insert(next.id);
                }
                cur = next;
            }
            Some(Stmt::BlockStmt(_)) => return count + 1,
            _ => return count,
        }
    }
}

fn check_if_else_chain(
    stmt: &IfStmt,
    min_threshold: usize,
    visited: &mut HashSet<u32>,
    pending: &mut Pending,
) {
    if !visited.insert(stmt.id) && stmt.id != 0 {
        return;
    }
    // `count_if_else_len` marks the chain visited as it walks, exactly where
    // upstream does — see its doc comment.
    //
    // `count_if_else_len` is non-negative by construction (0 on give-up).
    if usize::try_from(count_if_else_len(stmt, visited)).unwrap_or(0) >= min_threshold {
        report(
            pending,
            stmt.if_.0 as u32,
            "ifElseChain",
            "rewrite if-else to switch statement",
        );
    }
}

fn check_val_swap(pass: &Pass<'_>, stmts: &[Stmt], pending: &mut Pending) {
    // tmp := y; y = x; x = tmp
    for window in stmts.windows(3) {
        let (Stmt::AssignStmt(a), Stmt::AssignStmt(b), Stmt::AssignStmt(c)) =
            (&window[0], &window[1], &window[2])
        else {
            continue;
        };
        if a.tok != Some(Token::DEFINE)
            || b.tok != Some(Token::ASSIGN)
            || c.tok != Some(Token::ASSIGN)
        {
            continue;
        }
        if a.lhs.len() != 1
            || a.rhs.len() != 1
            || b.lhs.len() != 1
            || b.rhs.len() != 1
            || c.lhs.len() != 1
            || c.rhs.len() != 1
        {
            continue;
        }
        let tmp = &a.lhs[0];
        let y = &a.rhs[0];
        if !exprs_equal(&b.lhs[0], y) {
            continue;
        }
        let x = &b.rhs[0];
        if !exprs_equal(&c.lhs[0], x) || !exprs_equal(&c.rhs[0], tmp) {
            continue;
        }
        let Some(x_t) = rule_msg(pass, x) else {
            continue;
        };
        let Some(y_t) = rule_msg(pass, y) else {
            continue;
        };
        report(
            pending,
            assign_pos(a),
            "valSwap",
            format!("can re-write as `{y_t}, {x_t} = {x_t}, {y_t}`"),
        );
    }
}

fn check_flag_deref(pass: &Pass<'_>, star: &StarExpr, pending: &mut Pending) {
    let Expr::CallExpr(call) = star.x.as_ref() else {
        return;
    };
    let Some(name) = call_qualified_name(call) else {
        return;
    };
    let suggest = match name.as_str() {
        "flag.Bool" => "flag.BoolVar",
        "flag.Duration" => "flag.DurationVar",
        "flag.Float64" => "flag.Float64Var",
        "flag.Int" => "flag.IntVar",
        "flag.Int64" => "flag.Int64Var",
        "flag.String" => "flag.StringVar",
        "flag.Uint" => "flag.UintVar",
        "flag.Uint64" => "flag.Uint64Var",
        _ => return,
    };
    // Upstream interpolates the whole deref expression, arguments included.
    let whole =
        rule_msg(pass, &Expr::StarExpr(star.clone())).unwrap_or_else(|| format!("*{name}(...)"));
    report(
        pending,
        star.star.0 as u32,
        "flagDeref",
        format!("immediate deref in {whole} is most likely an error; consider using {suggest}"),
    );
}

fn check_bad_call(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    // Builtin `append` only — go-critic's `append($_)` does not match methods
    // named `append` (e.g. `cmd.append(app)`).
    if matches!(call.fun.as_ref(), Expr::Ident(id) if id.name == "append")
        && call.args.len() == 1
        && !call.ellipsis.is_valid()
    {
        report(
            pending,
            call.fun.pos().0 as u32,
            "badCall",
            "no-op append call, probably missing arguments",
        );
    }

    // Every remaining badCall rule is a plain `f($_, ...)` pattern, and gogrep
    // compiles those to opNonVariadicCallExpr: a call that spreads a slice with
    // `...` carries a valid Ellipsis and never matches. `filepath.Join(elems...)`
    // is the case that shows up in the wild — one arg syntactically, but not the
    // one-element Join the rule is about.
    if call.ellipsis.is_valid() {
        return;
    }

    let Some(name) = name.get(pass) else {
        return;
    };
    match name {
        n if (n == "filepath.Join"
            || n == "path/filepath.Join"
            || n.ends_with("/filepath.Join"))
            && call.args.len() == 1 =>
        {
            report(
                pending,
                call.fun.pos().0 as u32,
                "badCall",
                "suspicious Join on 1 argument",
            );
        }
        "strings.Replace" | "bytes.Replace" | "strings.SplitN" | "bytes.SplitN"
            if call.args.len() >= 4 || (name.ends_with("SplitN") && call.args.len() >= 3) =>
        {
            let idx = if name.ends_with("SplitN") { 2 } else { 3 };
            if let Some(arg) = call.args.get(idx) {
                if code::is_integer_constant(pass, arg, 0) || is_int_lit(arg, 0) {
                    report(
                        pending,
                        arg.pos().0 as u32,
                        "badCall",
                        "suspicious arg 0, probably meant -1",
                    );
                }
            }
        }
        _ => {}
    }
}

fn check_assign_op(pass: &Pass<'_>, assign: &AssignStmt, pending: &mut Pending) {
    if assign.tok != Some(Token::ASSIGN) || assign.lhs.len() != 1 || assign.rhs.len() != 1 {
        return;
    }
    let lhs = &assign.lhs[0];
    let Expr::BinaryExpr(bin) = &assign.rhs[0] else {
        return;
    };
    if !exprs_equal(lhs, &bin.x) {
        return;
    }
    // `.Where(m["x"].Pure)`: ruleguard's `isPure` walks the whole expression,
    // and the only call it accepts is a type conversion. dapr writes
    // `executionMap[ctx.GetTaskExecutionID()] = executionMap[…] + 1`, where
    // rewriting to `++` would call the getter once instead of twice.
    //
    // An assignment target is never a slice expression, a type assertion or a
    // function literal, so this is the one `Pure` site where `isPure` and
    // `typep.SideEffectFree` cannot disagree.
    if !is_pure(pass, lhs) {
        return;
    }
    // `Report("replace `$$` with `$x += $y`")`: every capture is the source
    // text as written (`sum = sum + k*2` reports `k*2`, which re-printing
    // spells `k * 2`), cut to `<...>` past 95 bytes. The `+ 1` / `- 1` rules
    // come first in the group and gogrep compares the literal by value, so
    // `x = x + 0x1` is `x++` too.
    let Some(whole) = rule_msg_stmt(pass, &Stmt::AssignStmt(assign.clone())) else {
        return;
    };
    let Some(x_t) = rule_msg(pass, lhs) else {
        return;
    };
    let Some(y_t) = rule_msg(pass, &bin.y) else {
        return;
    };
    let one = gogrep_int_lit(&bin.y, 1);
    let msg = match bin.op {
        Token::ADD if one => format!("replace `{whole}` with `{x_t}++`"),
        Token::SUB if one => format!("replace `{whole}` with `{x_t}--`"),
        Token::ADD => format!("replace `{whole}` with `{x_t} += {y_t}`"),
        Token::SUB => format!("replace `{whole}` with `{x_t} -= {y_t}`"),
        Token::MUL => format!("replace `{whole}` with `{x_t} *= {y_t}`"),
        Token::QUO => format!("replace `{whole}` with `{x_t} /= {y_t}`"),
        Token::REM => format!("replace `{whole}` with `{x_t} %= {y_t}`"),
        Token::AND => format!("replace `{whole}` with `{x_t} &= {y_t}`"),
        Token::OR => format!("replace `{whole}` with `{x_t} |= {y_t}`"),
        Token::XOR => format!("replace `{whole}` with `{x_t} ^= {y_t}`"),
        Token::SHL => format!("replace `{whole}` with `{x_t} <<= {y_t}`"),
        Token::SHR => format!("replace `{whole}` with `{x_t} >>= {y_t}`"),
        Token::AndNot => format!("replace `{whole}` with `{x_t} &^= {y_t}`"),
        _ => return,
    };
    report(pending, assign_pos(assign), "assignOp", msg);
}

/// The `$x` positions of each `dupArg` call pattern, with the arity the
/// pattern fixes.
///
/// Upstream is a ruleguard rule, and most of its patterns are
/// `pkg.Fn($x, $x)` — but three are not: `strings.Replace($_, $x, $x, $_)` and
/// `strings.ReplaceAll($_, $x, $x)` compare arguments **1 and 2**, and
/// `draw.Draw($x, $_, $x, $_, $_)` compares **0 and 2**. guff compared 0 and 1
/// for every name it knew, and did not know those three at all.
///
/// The names are spelled by **import path**, because ruleguard resolves the
/// package rather than matching the qualifier's spelling: measured, an aliased
/// `gotypes "go/types"` is still reported, and a local package whose name
/// happens to be `strings` or `draw` is not.
const DUP_ARG_CALLS: &[(&str, usize, usize, usize)] = &[
    ("copy", 2, 0, 1),
    ("cmp.Compare", 2, 0, 1),
    ("maps.Equal", 2, 0, 1),
    ("math.Dim", 2, 0, 1),
    ("math.Max", 2, 0, 1),
    ("math.Min", 2, 0, 1),
    ("reflect.Copy", 2, 0, 1),
    ("reflect.DeepEqual", 2, 0, 1),
    ("slices.Compare", 2, 0, 1),
    ("slices.Equal", 2, 0, 1),
    ("strings.Contains", 2, 0, 1),
    ("strings.Compare", 2, 0, 1),
    ("strings.EqualFold", 2, 0, 1),
    ("strings.HasPrefix", 2, 0, 1),
    ("strings.HasSuffix", 2, 0, 1),
    ("strings.Index", 2, 0, 1),
    ("strings.LastIndex", 2, 0, 1),
    ("strings.Split", 2, 0, 1),
    ("strings.SplitAfter", 2, 0, 1),
    ("strings.SplitAfterN", 3, 0, 1),
    ("strings.SplitN", 3, 0, 1),
    ("strings.Replace", 4, 1, 2),
    ("strings.ReplaceAll", 3, 1, 2),
    ("bytes.Contains", 2, 0, 1),
    ("bytes.Compare", 2, 0, 1),
    ("bytes.Equal", 2, 0, 1),
    ("bytes.EqualFold", 2, 0, 1),
    ("bytes.HasPrefix", 2, 0, 1),
    ("bytes.HasSuffix", 2, 0, 1),
    ("bytes.Index", 2, 0, 1),
    ("bytes.LastIndex", 2, 0, 1),
    ("bytes.Split", 2, 0, 1),
    ("bytes.SplitAfter", 2, 0, 1),
    ("bytes.SplitAfterN", 3, 0, 1),
    ("bytes.SplitN", 3, 0, 1),
    ("bytes.Replace", 4, 1, 2),
    ("bytes.ReplaceAll", 3, 1, 2),
    ("go/types.Identical", 2, 0, 1),
    ("go/types.IdenticalIgnoreTags", 2, 0, 1),
    ("image/draw.Draw", 5, 0, 2),
];

fn check_dup_arg(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    // `m.Match(`$x.Equal($x)`, `$x.Equals($x)`, `$x.Compare($x)`, `$x.Cmp($x)`)
    //  .Where(m["x"].Pure)`
    //
    // Purely syntactic, as gogrep always is: measured, it fires on a *field* of
    // function type named `Equal`, and on a variadic method called with one
    // argument — but not on the same variadic method called with two, because
    // the pattern fixes the arity at one.
    if call.args.len() == 1 {
        if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
            if matches!(sel.sel.name.as_str(), "Equal" | "Equals" | "Compare" | "Cmp")
                && exprs_equal(&sel.x, &call.args[0])
                && is_pure(pass, &sel.x)
            {
                report(
                    pending,
                    call.fun.pos().0 as u32,
                    "dupArg",
                    "suspicious method call with the same argument and receiver".to_string(),
                );
            }
        }
        return;
    }
    if call.args.len() < 2 {
        return;
    }
    let Some(name) = name.get(pass) else {
        return;
    };
    let Some(&(_, arity, i, j)) = DUP_ARG_CALLS.iter().find(|(n, ..)| *n == name) else {
        return;
    };
    if call.args.len() != arity {
        return;
    }
    if !exprs_equal(&call.args[i], &call.args[j]) {
        return;
    }
    // `.Where(m["x"].Pure)`, on `$x` only — the `$_` holes are unconstrained,
    // so `strings.Replace(mk(), s, s, n)` is still a finding.
    if !is_pure(pass, &call.args[i]) {
        return;
    }
    let whole = rule_msg(pass, &Expr::CallExpr(call.clone())).unwrap_or_else(|| format!("{name}(...)"));
    report(
        pending,
        call.fun.pos().0 as u32,
        "dupArg",
        format!("suspicious duplicated args in {whole}"),
    );
}

fn stmt_text(stmt: &Stmt) -> Option<String> {
    match stmt {
        Stmt::ExprStmt(e) => expr_text(&e.x).map(|x| format!("{x};")),
        Stmt::ReturnStmt(r) => {
            let parts: Option<Vec<_>> = r.results.iter().map(expr_text).collect();
            Some(format!("return {};", parts?.join(", ")))
        }
        Stmt::AssignStmt(a) => {
            let lhs: Option<Vec<_>> = a.lhs.iter().map(expr_text).collect();
            let rhs: Option<Vec<_>> = a.rhs.iter().map(expr_text).collect();
            let op = match a.tok {
                Some(Token::DEFINE) => ":=",
                Some(Token::ASSIGN) | None => "=",
                Some(t) => t.as_str(),
            };
            Some(format!("{} {} {};", lhs?.join(", "), op, rhs?.join(", ")))
        }
        Stmt::IncDecStmt(i) => {
            let x = expr_text(&i.x)?;
            let op = if i.tok == Token::INC { "++" } else { "--" };
            Some(format!("{x}{op};"))
        }
        Stmt::BlockStmt(b) => block_text(b),
        Stmt::IfStmt(i) => {
            let cond = expr_text(&i.cond)?;
            let body = block_text(&i.body)?;
            // The init statement is part of the comparison: dropping it made
            // `if err := f(a); err != nil {…}` and `if err := f(b); err != nil
            // {…}` render identically, so `dupBranchBody` reported branches
            // that differ only in the call (kubernetes `wsstream/stream.go`).
            let init = match &i.init {
                Some(s) => format!("{} ", stmt_text(s)?),
                None => String::new(),
            };
            match &i.else_ {
                Some(e) => {
                    let else_t = stmt_text(e)?;
                    Some(format!("if {init}{cond} {body} else {else_t}"))
                }
                None => Some(format!("if {init}{cond} {body}")),
            }
        }
        // The whole call, arguments included. These used to render as
        // `go f(...);`, eliding every argument, so two branches calling the
        // same function with *different* arguments compared equal and
        // `dupBranchBody` reported them. cometbft
        // `consensus/byzantine_test.go:512` broadcasts `proposal1` in one
        // branch and `proposal2` in the other:
        //
        //     if i < len(peers)/2 {
        //         go sendProposalAndParts(height, round, cs, peer, proposal1, …)
        //     } else {
        //         go sendProposalAndParts(height, round, cs, peer, proposal2, …)
        //     }
        //
        // Upstream compares with `astequal.Stmt`, which is structural, so the
        // arguments have always counted there.
        Stmt::DeferStmt(d) => Some(format!("defer {};", call_syntax_text(&d.call)?)),
        Stmt::GoStmt(g) => Some(format!("go {};", call_syntax_text(&g.call)?)),
        Stmt::BranchStmt(b) => Some(format!("{};", b.tok.as_str())),
        Stmt::EmptyStmt(_) => Some(";".into()),
        _ => None,
    }
}

/// A call rendered the way [`expr_text`] renders `Expr::CallExpr`, for the
/// statement forms that hold a `CallExpr` directly (`go`, `defer`).
fn call_syntax_text(call: &CallExpr) -> Option<String> {
    let fun = expr_text(&call.fun)?;
    let args: Option<Vec<_>> = call.args.iter().map(expr_text).collect();
    let ellipsis = if call.ellipsis.is_valid() { "..." } else { "" };
    Some(format!("{fun}({}{ellipsis})", args?.join(", ")))
}

fn block_text(body: &BlockStmt) -> Option<String> {
    let parts: Option<Vec<_>> = body.list.iter().map(stmt_text).collect();
    Some(format!("{{{}}}", parts?.join("")))
}

fn check_dup_branch_body(stmt: &IfStmt, pending: &mut Pending) {
    let Some(Stmt::BlockStmt(else_body)) = stmt.else_.as_deref() else {
        return;
    };
    let Some(then_t) = block_text(&stmt.body) else {
        return;
    };
    let Some(else_t) = block_text(else_body) else {
        return;
    };
    if then_t == else_t {
        report(
            pending,
            stmt.if_.0 as u32,
            "dupBranchBody",
            "both branches in if statement have same body",
        );
    }
}

/// `resultIsFloat`: `c.ctx.TypeOf(expr).(*types.Basic)` carrying `IsFloat`.
///
/// A **type assertion**, so neither `Underlying()` nor `Unalias()`: measured,
/// upstream reports both `mf/mf` for a defined `type MyF float64` and
/// `af == af` for an alias `type AF = float64`, because neither type is a
/// `*types.Basic`. Only a spelled-out `float32`/`float64` (or `complex`)
/// silences the six float-sensitive operators.
fn result_is_float(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let TypeData::Basic(b) = artifacts.types.get(typ) else {
        return false;
    };
    b.info().contains(IS_FLOAT)
}

fn check_dup_sub_expr(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    let watch = matches!(
        bin.op,
        Token::LOR
            | Token::LAND
            | Token::OR
            | Token::AND
            | Token::XOR
            | Token::LSS
            | Token::GTR
            | Token::AndNot
            | Token::REM
            | Token::EQL
            | Token::NEQ
            | Token::LEQ
            | Token::GEQ
            | Token::QUO
            | Token::SUB
    );
    if !watch {
        return;
    }
    // `if c.resultIsFloat(expr.X) && c.floatOpsSet[expr.Op] { return }`. The six
    // operators below are the ones where two equal float operands can still be
    // meaningful — `f == f` is the NaN test, `f - f` normalises a signed zero —
    // so upstream stays quiet on them. guff reported both.
    let float_op = matches!(
        bin.op,
        Token::EQL | Token::NEQ | Token::LEQ | Token::GEQ | Token::QUO | Token::SUB
    );
    if float_op && result_is_float(pass, &bin.x) {
        return;
    }
    // `typep.SideEffectFree(c.ctx.TypesInfo, expr)` on the whole binary
    // expression, which is that predicate on both operands (its `BinaryExpr`
    // arm, and a binary operator is never `<-`). guff checked AST equality
    // alone, so `rand.Int() == rand.Int()` and `(<-ch) == (<-ch)` were
    // findings — two calls, or two receives, are not the same value.
    if !side_effect_free(pass, &bin.x) || !side_effect_free(pass, &bin.y) {
        return;
    }
    if !exprs_equal(&bin.x, &bin.y) {
        return;
    }
    report(
        pending,
        bin.x.pos().0 as u32,
        "dupSubExpr",
        format!(
            "suspicious identical LHS and RHS for `{}` operator",
            bin.op.as_str()
        ),
    );
}

fn unquote_basic_string(value: &str) -> Option<String> {
    if value.len() >= 2 && (value.starts_with('"') || value.starts_with('`')) {
        Some(value[1..value.len() - 1].to_string())
    } else {
        None
    }
}

fn check_flag_name(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    let (pkg_ok, sym) = if let Some(rest) = name.strip_prefix("flag.") {
        (true, rest)
    } else {
        return;
    };
    if !pkg_ok {
        return;
    }
    let arg_idx = match sym {
        "Bool" | "Duration" | "Float64" | "String" | "Int" | "Int64" | "Uint" | "Uint64" => 0usize,
        "BoolVar" | "DurationVar" | "Float64Var" | "StringVar" | "IntVar" | "Int64Var"
        | "UintVar" | "Uint64Var" => 1usize,
        _ => return,
    };
    let Some(arg) = call.args.get(arg_idx) else {
        return;
    };
    let Some(flag) = code::expr_to_string(pass, arg).or_else(|| {
        if let Expr::BasicLit(lit) = arg {
            unquote_basic_string(&lit.value)
        } else {
            None
        }
    }) else {
        return;
    };
    let pos = call.fun.pos().0 as u32;
    if flag.is_empty() {
        report(pending, pos, "flagName", "empty flag name");
    } else if flag.starts_with('-') {
        report(
            pending,
            pos,
            "flagName",
            format!("flag name {flag:?} should not start with a hyphen"),
        );
    } else if flag.contains('=') {
        report(
            pending,
            pos,
            "flagName",
            format!("flag name {flag:?} should not contain '='"),
        );
    } else if flag.contains(' ') {
        report(
            pending,
            pos,
            "flagName",
            format!("flag name {flag:?} contains whitespace"),
        );
    }
}

/// go-critic's mapKey gate: the literal's *type* must be a map whose key kind
/// is `string`.
///
/// Two things ride on using the type rather than the `map[K]V` syntax. A nested
/// literal with an elided type (`map[string]map[string]int{"a": {…}}`) has no
/// type expression at all and still counts, and `map[*User]T` is out however
/// map-shaped it reads — the checker is about string keys, so a pointer key
/// that happens to repeat is the compiler's business, not this checker's.
fn is_string_keyed_map(pass: &Pass<'_>, lit: &CompositeLit) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(tv) = info.types.get(&lit.id) else {
        return false;
    };
    let under = tv.typ.underlying(&artifacts.types);
    let TypeData::Map(m) = artifacts.types.get(under) else {
        return false;
    };
    let key_under = m.key().underlying(&artifacts.types);
    // `HasStringKind` is `Kind() == types.String` — untyped string does not
    // reach a map key type, so the narrow test is the faithful one.
    matches!(
        artifacts.types.get(key_under),
        TypeData::Basic(b) if b.kind() == BasicKind::String
    )
}

fn check_map_key(pass: &Pass<'_>, lit: &CompositeLit, pending: &mut Pending) {
    if lit.elts.len() < 2 {
        return;
    }
    if !is_string_keyed_map(pass, lit) {
        return;
    }
    // Upstream runs these as two independent walks, so a literal that makes
    // `checkWhitespace` give up still gets its duplicate keys reported.
    check_map_key_whitespace(lit, pending);
    check_map_key_duplicates(pass, lit, pending);
}

fn check_map_key_whitespace(lit: &CompositeLit, pending: &mut Pending) {
    let mut whitespace_key: Option<(u32, String)> = None;
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        let Expr::BasicLit(basic) = kv.key.as_ref() else {
            continue;
        };
        let Some(s) = unquote_basic_string(&basic.value) else {
            continue;
        };
        if s.is_empty() || !s.contains(' ') {
            continue;
        }
        if whitespace_key.is_some() {
            return; // already seen one → more than one is not suspicious
        }
        if s == " " {
            return; // a space key: the map may be about spaces. Give up.
        }
        let bad = (s.starts_with(' ') && !s.starts_with("  "))
            || (s.ends_with(' ') && !s.ends_with("  "));
        if !bad {
            return; // padding, or a legitimate part of the key. Give up.
        }
        whitespace_key = Some((kv.key.pos().0 as u32, expr_text(&kv.key).unwrap_or(s)));
    }
    if let Some((pos, key)) = whitespace_key {
        report(
            pending,
            pos,
            "mapKey",
            format!("suspicious whitespace in {key} key"),
        );
    }
}

fn check_map_key_duplicates(
    pass: &Pass<'_>,
    lit: &CompositeLit,
    pending: &mut Pending,
) {
    let mut seen_non_basic = HashSet::new();
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        if matches!(kv.key.as_ref(), Expr::BasicLit(_)) {
            continue; // basic lits are the compiler's job
        }
        if !side_effect_free(pass, &kv.key) {
            continue;
        }
        let Some(text) = expr_text(&kv.key) else {
            continue;
        };
        if !seen_non_basic.insert(text.clone()) {
            let text = node_text(pass, &kv.key).unwrap_or(text);
            report(
                pending,
                kv.key.pos().0 as u32,
                "mapKey",
                format!("suspicious duplicate {text} key"),
            );
        }
    }
}

fn check_off_by1(pass: &Pass<'_>, index: &IndexExpr, pending: &mut Pending) {
    let Expr::CallExpr(call) = index.index.as_ref() else {
        return;
    };
    let is_len = match call.fun.as_ref() {
        Expr::Ident(id) => id.name == "len",
        _ => false,
    };
    if !is_len || call.args.len() != 1 || call.ellipsis.is_valid() {
        return;
    }
    if !exprs_equal(&index.x, &call.args[0]) {
        return;
    }
    // `Where(m["x"].Pure && m["x"].Type.Is(`[]$_`))`: an unnamed slice only —
    // `a[len(a)]` on an array, a string or a map is not this rule's — and an
    // operand without calls.
    if !is_unnamed_slice(pass, &index.x) || !is_pure(pass, &index.x) {
        return;
    }
    let Some(x) = rule_text(pass, &index.x) else {
        return;
    };
    let x_msg = ruleguard_truncate(&x);
    // `m.Match("$x[len($x)]").Suggest("$x[len($x)-1]")`: the message cuts the
    // capture to `<...>`, the fix does not.
    report_fix(
        pending,
        index.x.pos().0 as u32,
        "offBy1",
        format!("index expr always panics; maybe you wanted {x_msg}[len({x_msg})-1]?"),
        index.x.pos().0 as u32,
        (index.rbrack.0 + 1) as u32,
        format!("{x}[len({x})-1]"),
    );
}

/// ruleguard's `Type.Is(`[]$_`)`: the recorded type is a `*types.Slice` —
/// not a named slice, an array or a string, and not an alias of a slice
/// either (typematch's `opSlice` does `typ.(*types.Slice)` without unaliasing,
/// so `type A = []int` is measured not to match).
fn is_unnamed_slice(pass: &Pass<'_>, e: &Expr) -> bool {
    let Some(typ) = type_of(pass, e) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    matches!(artifacts.types.get(typ), TypeData::Slice(_))
}

/// upstream `offBy1`'s fourth rule, on **slice** expressions:
///
/// ```text
/// m.Match(
///     `$s[strings.Index($s, $_):]`,
///     `$s[:strings.Index($s, $_)]`,
///     `$s[bytes.Index($s, $_):]`,
///     `$s[:bytes.Index($s, $_)]`).
///     Report(`Index() can return -1; maybe you wanted to do Index()+1`)
/// ```
///
/// The sliced expression and `Index`'s first argument have to be the same
/// text. guff implemented only the `$x[len($x)]` rule, which is an
/// `IndexExpr`; these four are `SliceExpr` and were simply absent.
/// cluster-api's `segment[:strings.Index(segment, leftArrayDelim)]` is one,
/// and it surfaced as nolintlint calling its `//nolint:gocritic` unused.
fn check_off_by1_slice(slice: &guff::ast::SliceExpr, pending: &mut Pending) {
    if slice.slice3 {
        return;
    }
    // Exactly one of low/high, matching the four patterns above.
    let bound = match (slice.low.as_deref(), slice.high.as_deref()) {
        (Some(low), None) => low,
        (None, Some(high)) => high,
        _ => return,
    };
    // gogrep does not look through parentheses: `s[(strings.Index(s, x)):]`
    // is no match.
    let Expr::CallExpr(call) = bound else {
        return;
    };
    if call.args.len() != 2 {
        return;
    }
    let name = call_qualified_name_of_expr(&call.fun);
    if !matches!(name.as_deref(), Some("strings.Index") | Some("bytes.Index")) {
        return;
    }
    if !exprs_equal(&slice.x, &call.args[0]) {
        return;
    }
    report(
        pending,
        slice.x.pos().0 as u32,
        "offBy1",
        "Index() can return -1; maybe you wanted to do Index()+1".to_string(),
    );
}

/// upstream `offBy1`'s second and third rules, on a statement list:
///
/// ```text
/// m.Match(
///     `$i := strings.Index($s, $_); $_ := $slicing[$i:]`,
///     `$i := strings.Index($s, $_); $_ = $slicing[$i:]`,
///     `$i := bytes.Index($s, $_); $_ := $slicing[$i:]`,
///     `$i := bytes.Index($s, $_); $_ = $slicing[$i:]`).
///     Where(m["s"].Text == m["slicing"].Text).
///     Report(`Index() can return -1; maybe you wanted to do $s[$i+1:]`).
///     At(m["slicing"])
/// // and the same four with `$slicing[:$i]`, reporting `$s[:$i+1]`
/// ```
///
/// The two statements are adjacent (no `$*_` between them). Each alternative
/// is its own rule and reports every match in the list, resuming after the
/// matched pair. `Text` is the source as written, so `(s)[:i]` after
/// `strings.Index(s, …)` does not match. guff had only the fourth rule
/// ([`check_off_by1_slice`]).
fn check_off_by1_list(pass: &Pass<'_>, stmts: &[Stmt], pending: &mut Pending) {
    if stmts.len() < 2 || !stmts.iter().any(|s| matches!(s, Stmt::AssignStmt(a) if a.tok == Some(Token::DEFINE))) {
        return;
    }
    // `$i := strings.Index($s, $_)` / `bytes.Index` → `(pkg, $i, $s)`.
    let index_def = |stmt: &'_ Stmt| -> Option<(&'static str, Expr, Expr)> {
        let Stmt::AssignStmt(a) = stmt else {
            return None;
        };
        if a.tok != Some(Token::DEFINE) || a.lhs.len() != 1 || a.rhs.len() != 1 {
            return None;
        }
        let Expr::CallExpr(call) = &a.rhs[0] else {
            return None;
        };
        if call.args.len() != 2 || call.ellipsis.is_valid() || !is_bare_pkg_selector_call(call) {
            return None;
        }
        let pkg = match CallName::new(call).get(pass)? {
            "strings.Index" => "strings",
            "bytes.Index" => "bytes",
            _ => return None,
        };
        Some((pkg, a.lhs[0].clone(), call.args[0].clone()))
    };
    // `$_ := $slicing[$i:]` / `$_ = $slicing[:$i]` → `($slicing, tok, from)`.
    let slicing = |stmt: &'_ Stmt, i: &Expr| -> Option<(Expr, Token, bool)> {
        let Stmt::AssignStmt(a) = stmt else {
            return None;
        };
        let tok = a.tok?;
        if !matches!(tok, Token::DEFINE | Token::ASSIGN) || a.lhs.len() != 1 || a.rhs.len() != 1 {
            return None;
        }
        let Expr::SliceExpr(se) = &a.rhs[0] else {
            return None;
        };
        if se.slice3 {
            return None;
        }
        let from = match (se.low.as_deref(), se.high.as_deref()) {
            (Some(low), None) if astequal_expr(low, i) => true,
            (None, Some(high)) if astequal_expr(high, i) => false,
            _ => return None,
        };
        Some(((*se.x).clone(), tok, from))
    };
    // One rule per (pkg, tok, from): each walks the list on its own.
    for from_rule in [true, false] {
        for pkg_rule in ["strings", "bytes"] {
            for tok_rule in [Token::DEFINE, Token::ASSIGN] {
                let mut at = 0;
                while at + 1 < stmts.len() {
                    let found = (at..stmts.len() - 1).find_map(|k| {
                        let (pkg, i, s) = index_def(&stmts[k])?;
                        if pkg != pkg_rule {
                            return None;
                        }
                        let (x, tok, from) = slicing(&stmts[k + 1], &i)?;
                        if tok != tok_rule || from != from_rule {
                            return None;
                        }
                        let s_t = rule_text(pass, &s)?;
                        let i_t = rule_text(pass, &i)?;
                        (rule_text(pass, &x)? == s_t).then_some((k, x, s_t, i_t))
                    });
                    let Some((k, x, s_t, i_t)) = found else {
                        break;
                    };
                    let (s_t, i_t) = (ruleguard_truncate(&s_t), ruleguard_truncate(&i_t));
                    let suggest = if from_rule {
                        format!("{s_t}[{i_t}+1:]")
                    } else {
                        format!("{s_t}[:{i_t}+1]")
                    };
                    report(
                        pending,
                        x.pos().0 as u32,
                        "offBy1",
                        format!("Index() can return -1; maybe you wanted to do {suggest}"),
                    );
                    at = k + 2;
                }
            }
        }
    }
}

/// `lintutil.FindNode(stmt, nil, astequal(x.(ty)))`: the first match of the
/// statement, and only that one — a later one is never looked at.
fn first_matching_assert<'s>(
    stmt: &'s Stmt,
    want_x: &Expr,
    want_ty: &Expr,
) -> Option<&'s TypeAssertExpr> {
    let mut found = None;
    walk::preorder(walk::stmt_ref(stmt), |n| {
        if let NodeRef::TypeAssertExpr(a) = n {
            if a.ty.as_ref().is_some_and(|t| exprs_equal(t, want_ty)) && exprs_equal(&a.x, want_x) {
                found = Some(a);
            }
        }
        found.is_none()
    });
    found
}

/// `identOf`: the identifier whose object stands for `x`. No arm for a
/// parenthesized expression or a call, so those have none.
fn ident_of(x: &Expr) -> Option<&Ident> {
    match x {
        Expr::Ident(id) => Some(id),
        Expr::SelectorExpr(s) => Some(&s.sel),
        Expr::TypeAssertExpr(a) => ident_of(&a.x),
        Expr::IndexExpr(ix) => ident_of(&ix.x),
        Expr::StarExpr(st) => ident_of(&st.x),
        Expr::SliceExpr(sl) => ident_of(&sl.x),
        _ => None,
    }
}

/// `types.Info.ObjectOf`.
fn object_of(pass: &Pass<'_>, id: &Ident) -> Option<ObjectId> {
    let info = pass.types_info()?;
    info.defs
        .get(&id.id)
        .copied()
        .flatten()
        .or_else(|| info.uses.get(&id.id).copied())
}

fn check_type_switch_var(pass: &Pass<'_>, stmt: &TypeSwitchStmt, pending: &mut Pending) {
    // Already has `v := x.(type)` form.
    if matches!(stmt.assign.as_ref(), Stmt::AssignStmt(_)) {
        return;
    }
    let Stmt::ExprStmt(es) = stmt.assign.as_ref() else {
        return;
    };
    let Expr::TypeAssertExpr(ta) = &es.x else {
        return;
    };
    if ta.ty.is_some() {
        return; // not `.(type)`
    }
    let x = ta.x.as_ref();
    // The assertion has to be about the *same* `x`: one that shadows it in the
    // clause does not count.
    let Some(object) = ident_of(x).and_then(|id| object_of(pass, id)) else {
        return;
    };
    let mut count = 0;
    for s in &stmt.body.list {
        let Stmt::CaseClause(cc) = s else {
            continue;
        };
        if cc.list.len() != 1 {
            continue;
        }
        if cc.body.iter().any(|body_stmt| {
            first_matching_assert(body_stmt, x, &cc.list[0])
                .and_then(|a| ident_of(&a.x))
                .and_then(|id| object_of(pass, id))
                == Some(object)
        }) {
            count += 1;
        }
    }
    if count > 0 {
        let msg = if count == 1 { "case" } else { "cases" };
        report(
            pending,
            stmt.switch.0 as u32,
            "typeSwitchVar",
            format!("{count} {msg} can benefit from type switch with assignment"),
        );
    }
}

fn unparen(expr: &Expr) -> &Expr {
    match expr {
        Expr::ParenExpr(p) => unparen(&p.x),
        other => other,
    }
}

fn check_bad_cond_expr(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    if bin.op != Token::LAND {
        return;
    }
    let Expr::BinaryExpr(lhs) = unparen(&bin.x) else {
        return;
    };
    let Expr::BinaryExpr(rhs) = unparen(&bin.y) else {
        return;
    };
    // `x == a && x == b`
    //
    // Upstream's `equalToBoth` asks for one more thing than the shape:
    //
    //     return lhs.Op == token.EQL && rhs.Op == token.EQL &&
    //         astequal.Expr(lhs.X, rhs.X) &&
    //         typep.SideEffectFree(c.ctx.TypesInfo, lhs.Y) &&
    //         typep.SideEffectFree(c.ctx.TypesInfo, rhs.Y)
    //
    // and `typep.SideEffectFree` counts a `CallExpr` as free **only when it is
    // a type conversion** (`IsTypeExpr(expr.Fun)`). `len(v)` is a builtin call,
    // not a conversion, so `i == len(v) && i == len(o)` is not reported —
    // cluster-api `util/version/version.go:77` is exactly that, and guff
    // reported it alone. [`side_effect_free`] is already the port of that
    // predicate; this check simply was not asking it.
    if lhs.op == Token::EQL
        && rhs.op == Token::EQL
        && exprs_equal(&lhs.x, &rhs.x)
        && side_effect_free(pass, &lhs.y)
        && side_effect_free(pass, &rhs.y)
    {
        let text = binary_text(pass, bin).unwrap_or_else(|| "cond".into());
        report(
            pending,
            bin.x.pos().0 as u32,
            "badCond",
            format!("`{text}` condition is suspicious"),
        );
        return;
    }
    // `x < a && x > b` where a < b (constants)
    if lhs.op == Token::LSS && rhs.op == Token::GTR && exprs_equal(&lhs.x, &rhs.x) {
        let value = |e: &Expr| pass.types_info()?.types.get(&e.id())?.val.clone();
        let (Some(a), Some(b)) = (value(&lhs.y), value(&rhs.y)) else {
            return;
        };
        if guff_constant::compare(a, Token::LSS, b) {
            let text = binary_text(pass, bin).unwrap_or_else(|| "cond".into());
            report(
                pending,
                bin.x.pos().0 as u32,
                "badCond",
                format!("`{text}` condition is always false"),
            );
        }
    }
}

/// `lintutil.CouldBeMutated`: whether `dst` can be modified inside `body`.
fn could_be_mutated(pass: &Pass<'_>, body: &BlockStmt, dst: &Expr) -> bool {
    // `IsImmutable`
    if matches!(dst, Expr::BasicLit(_)) {
        return false;
    }
    let tv = pass.types_info().and_then(|info| info.types.get(&dst.id()));
    if tv.is_some_and(|tv| !matches!(tv.mode, OperandMode::Variable | OperandMode::MapIndex)) {
        return false;
    }
    if tv.is_some_and(|tv| {
        pass.pkg().type_artifacts.as_ref().is_some_and(|a| {
            matches!(a.types.get(tv.typ.underlying(&a.types)), TypeData::Pointer(_))
        })
    }) {
        return true;
    }
    // For anything but an identifier upstream compares a variable that shadows
    // `dst` and is always nil there, so `xs[0] = 1` does not count.
    let Expr::Ident(dst) = dst else {
        return false;
    };
    let Some(object) = object_of(pass, dst) else {
        return true;
    };
    let is_dst = |x: &Expr| {
        matches!(x, Expr::Ident(id) if id.name == dst.name && object_of(pass, id) == Some(object))
    };
    let mut found = false;
    guff::walk::preorder(NodeRef::BlockStmt(body), |n| {
        found |= match n {
            NodeRef::UnaryExpr(u) => u.op == Token::AND && is_dst(&u.x),
            NodeRef::AssignStmt(a) => a.lhs.iter().any(is_dst),
            NodeRef::IncDecStmt(s) => is_dst(&s.x),
            _ => false,
        };
        !found
    });
    found
}

fn check_bad_cond_for(pass: &Pass<'_>, stmt: &guff::ast::ForStmt, pending: &mut Pending) {
    let Some(Stmt::AssignStmt(init)) = stmt.init.as_deref() else {
        return;
    };
    if init.tok != Some(Token::DEFINE) || init.lhs.len() != 1 || init.rhs.len() != 1 {
        return;
    }
    if !matches!(&init.rhs[0], Expr::BasicLit(l) if l.value == "0") {
        return;
    }
    let Expr::Ident(iter) = &init.lhs[0] else {
        return;
    };
    let Some(cond) = &stmt.cond else {
        return;
    };
    let Expr::BinaryExpr(bin) = cond else {
        return;
    };
    let (op_suggest, bound) = match bin.op {
        Token::GTR if matches!(&*bin.x, Expr::Ident(id) if id.name == iter.name) => {
            (Token::LSS, &*bin.y)
        }
        Token::LSS if matches!(&*bin.y, Expr::Ident(id) if id.name == iter.name) => {
            (Token::GTR, &*bin.x)
        }
        _ => return,
    };
    if !side_effect_free(pass, bound) {
        return;
    }
    let Some(Stmt::IncDecStmt(post)) = stmt.post.as_deref() else {
        return;
    };
    // (Upstream does not ask what the post statement increments.)
    if post.tok != Token::INC
        || could_be_mutated(pass, &stmt.body, bound)
        || could_be_mutated(pass, &stmt.body, &init.lhs[0])
    {
        return;
    }
    let mut suggest = bin.clone();
    suggest.op = op_suggest;
    let (Some(cond_t), Some(suggest)) = (node_text(pass, cond), binary_text(pass, &suggest)) else {
        return;
    };
    report(
        pending,
        stmt.for_.0 as u32,
        "badCond",
        format!("`{cond_t}` in loop; probably meant `{suggest}`?"),
    );
}

fn check_unlambda(pass: &Pass<'_>, fl: &FuncLit, pending: &mut Pending) {
    if fl.body.list.len() != 1 {
        return;
    }
    let Stmt::ReturnStmt(ret) = &fl.body.list[0] else {
        return;
    };
    if ret.results.len() != 1 {
        return;
    }
    let Expr::CallExpr(call) = &ret.results[0] else {
        return;
    };
    // Upstream `qualifiedName`: only simple `pkg.Func` / `ident` / `recv.Method`
    // where recv is an Ident — skip `LoadedData().HasSection` etc.
    if !is_simple_unlambda_callable(&call.fun) {
        return;
    }
    let Some(callable) = call_qualified_name(call).or_else(|| expr_text(&call.fun)) else {
        return;
    };
    // Skip builtins.
    if matches!(
        callable.as_str(),
        "len"
            | "cap"
            | "make"
            | "new"
            | "append"
            | "copy"
            | "delete"
            | "panic"
            | "recover"
            | "close"
            | "complex"
            | "real"
            | "imag"
            | "min"
            | "max"
            | "clear"
    ) {
        return;
    }
    // Skip type conversions (Fun is a type name, not a callable).
    if is_type_expr(pass, &call.fun) {
        return;
    }
    // Skip when Fun captures Vars that aren't non-pointer struct method values
    // (upstream #888 / #1007 — e.g. `externalURL.String`, local func vars).
    if unlambda_fun_has_disallowed_vars(pass, &call.fun) {
        return;
    }
    // Require identical types between the func lit and the callable.
    let Some(info) = pass.types_info() else {
        return;
    };
    let Some(fn_ty) = info.types.get(&fl.id).map(|tv| tv.typ) else {
        return;
    };
    let Some(callable_ty) = type_of(pass, &call.fun) else {
        return;
    };
    if !types_identical(pass, fn_ty, callable_ty) {
        return;
    }
    let Some(params) = &fl.ty.params else {
        return;
    };
    let mut expected: Vec<&str> = Vec::new();
    let mut has_ellipsis = false;
    for field in &params.list {
        if matches!(field.ty, Some(Expr::Ellipsis(_))) {
            has_ellipsis = true;
        }
        for name in &field.names {
            expected.push(name.name.as_str());
        }
    }
    if has_ellipsis {
        if !call.ellipsis.is_valid() {
            return;
        }
    }
    if call.args.len() != expected.len() {
        return;
    }
    for (arg, want) in call.args.iter().zip(expected.iter()) {
        match arg {
            Expr::Ident(id) if id.name == *want => {}
            _ => return,
        }
    }
    // Upstream renders the literal with `astfmt`, i.e. the real source text:
    // `func(s string) string { return strings.TrimSpace(s) }`. `expr_text` has
    // no case for a func literal's body, so it has to go through go/printer.
    let lit = Expr::FuncLit(Box::new(fl.clone()));
    let Some(lit_text) = node_text(pass, &lit)
        .or_else(|| expr_text(&lit))
        .or_else(|| Some(format!("func(...) {{ return {callable}(...) }}")))
    else {
        return;
    };
    report(
        pending,
        fl.ty.func.0 as u32,
        "unlambda",
        format!("replace `{lit_text}` with `{callable}`"),
    );
}

/// Upstream unlambda only handles simple callables (`fn`, `pkg.Fn`, `x.Method`
/// with Ident receiver) — not `LoadedData().HasSection`.
fn is_simple_unlambda_callable(fun: &Expr) -> bool {
    let fun = unparen_expr(fun);
    match fun {
        Expr::Ident(_) => true,
        Expr::SelectorExpr(sel) => matches!(unparen_expr(&sel.x), Expr::Ident(_)),
        _ => false,
    }
}

fn unparen_expr(e: &Expr) -> &Expr {
    let mut cur = e;
    while let Expr::ParenExpr(p) = cur {
        cur = &p.x;
    }
    cur
}

/// go-critic underef. `skipRecvDeref` (default true) leaves `(*p).M()` alone
/// when `M` has a pointer receiver.
fn check_underef(pass: &Pass<'_>, sel: &SelectorExpr, skip_recv_deref: bool, pending: &mut Pending) {
    if skip_recv_deref && is_ptr_recv_method_call(pass, sel) {
        return;
    }
    let Expr::ParenExpr(paren) = sel.x.as_ref() else {
        return;
    };
    let Expr::StarExpr(star) = paren.x.as_ref() else {
        return;
    };
    if !underef_check_star_expr(pass, &star.x) {
        return;
    }
    let (Some(whole), Some(inner)) = (
        node_text(pass, &Expr::SelectorExpr(sel.clone())),
        underef_text(pass, star),
    ) else {
        return;
    };
    report(
        pending,
        sel.x.pos().0 as u32,
        "underef",
        format!("could simplify {whole} to {inner}.{}", sel.sel.name),
    );
}

/// The `*ast.IndexExpr` half of the checker: `(*a)[0]` on a pointer to an
/// unnamed array. `checkArray` looks at the types as they are, not at what
/// they are underneath.
fn check_underef_array(pass: &Pass<'_>, ix: &IndexExpr, pending: &mut Pending) {
    let Expr::ParenExpr(paren) = &*ix.x else {
        return;
    };
    let Expr::StarExpr(star) = &*paren.x else {
        return;
    };
    let (Some(typ), Some(artifacts)) = (type_of(pass, &star.x), pass.pkg().type_artifacts.as_ref()) else {
        return;
    };
    let TypeData::Pointer(p) = artifacts.types.get(typ) else {
        return;
    };
    if !matches!(artifacts.types.get(p.elem()), TypeData::Array(_)) {
        return;
    }
    let (Some(whole), Some(inner), Some(index)) = (
        node_text(pass, &Expr::IndexExpr(ix.clone())),
        underef_text(pass, star),
        node_text(pass, &ix.index),
    ) else {
        return;
    };
    report(
        pending,
        ix.x.pos().0 as u32,
        "underef",
        format!("could simplify {whole} to {inner}[{index}]"),
    );
}

/// `underefChecker.underef`: the operand without its `*`, in parentheses when
/// it is itself a dereference.
fn underef_text(pass: &Pass<'_>, star: &StarExpr) -> Option<String> {
    let text = node_text(pass, &star.x)?;
    Some(if matches!(&*star.x, Expr::StarExpr(_)) {
        format!("({text})")
    } else {
        text
    })
}

/// go-critic `checkStarExpr`: the dereferenced operand must be a pointer, and
/// the pointee must be neither a pointer nor an **interface**.
///
/// ```go
/// typ, ok := c.ctx.TypeOf(expr.X).Underlying().(*types.Pointer)
/// if !ok { return false }
/// switch typ.Elem().Underlying().(type) {
/// case *types.Pointer, *types.Interface: return false
/// default: return true
/// }
/// ```
///
/// guff had no equivalent, so `(*p).M` where `p` is a `*SomeInterface` was a
/// finding. gitea keeps its indexers in an `atomic.Pointer[Indexer]` over an
/// interface and writes `(*globalIndexer.Load()).Close()` fourteen times.
fn underef_check_star_expr(pass: &Pass<'_>, x: &Expr) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(typ) = type_of(pass, x) else {
        return false;
    };
    let u = typ.underlying(&artifacts.types);
    let TypeData::Pointer(p) = artifacts.types.get(u) else {
        return false;
    };
    let elem = p.elem();
    let elem_u = elem.underlying(&artifacts.types);
    !matches!(
        artifacts.types.get(elem_u),
        TypeData::Pointer(_) | TypeData::Interface(_)
    )
}

/// True when `sel` is a method with a pointer receiver (go-critic
/// `isPtrRecvMethodCall`).
fn is_ptr_recv_method_call(pass: &Pass<'_>, sel: &SelectorExpr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(obj) = info.uses.get(&sel.sel.id).copied() else {
        return false;
    };
    let ObjectData::Func(f) = artifacts.objects.get(obj) else {
        return false;
    };
    let Some(sig) = f.typ() else {
        return false;
    };
    let Some(recv) = guff_types::signature::signature_recv(&artifacts.types, sig) else {
        return false;
    };
    let Some(recv_ty) = recv.typ(&artifacts.objects) else {
        return false;
    };
    let u = recv_ty.underlying(&artifacts.types);
    matches!(artifacts.types.get(u), TypeData::Pointer(_))
}

/// Upstream unlambda: skip if `Fun` contains a `Var` whose underlying type is
/// not a (non-pointer) struct — only those are safe method-value receivers.
fn unlambda_fun_has_disallowed_vars(pass: &Pass<'_>, fun: &Expr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut found = false;
    walk::inspect(walk::expr_ref(fun), |n| {
        let Some(n) = n else {
            return true;
        };
        if found {
            return false;
        }
        let NodeRef::Ident(id) = n else {
            return true;
        };
        let Some(&obj) = info.uses.get(&id.id) else {
            return true;
        };
        let ObjectData::Var(v) = artifacts.objects.get(obj) else {
            return true;
        };
        let under = v.typ().underlying(&artifacts.types);
        // Permit only non-pointer struct method values (`typep.IsStruct`).
        if !matches!(artifacts.types.get(under), TypeData::Struct(_)) {
            found = true;
            return false;
        }
        true
    });
    found
}

fn check_regexp_must(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    let suggest = match name {
        "regexp.Compile" => "regexp.MustCompile",
        "regexp.CompilePOSIX" => "regexp.MustCompilePOSIX",
        _ => return,
    };
    // `regexp.Compile($pat)` with `Where(m["pat"].Const)`: one argument with a
    // constant value, quoted **as written** — `"a"+"b"` and `longPat` stay
    // expressions, and a raw string keeps its backquotes.
    if call.args.len() != 1 || call.ellipsis.is_valid() {
        return;
    }
    let pat = &call.args[0];
    if code::expr_to_string(pass, pat).is_none() {
        return;
    }
    let Some(pat_s) = rule_msg(pass, pat) else {
        return;
    };
    report(
        pending,
        call.fun.pos().0 as u32,
        "regexpMust",
        format!("for const patterns like {pat_s}, use {suggest}"),
    );
}

/// The upstream `bytes.SplitN` rule is `bytes.SplitN(b, []byte("."), -1)`:
/// `b` and `"."` are written without `$`, so ruleguard matches them literally.
fn is_bytes_splitn_literal_form(call: &CallExpr) -> bool {
    if call.args.len() != 3 {
        return false;
    }
    if !matches!(&call.args[0], Expr::Ident(id) if id.name == "b") {
        return false;
    }
    let Some(inner) = is_byte_slice_conv(&call.args[1]) else {
        return false;
    };
    matches!(inner, Expr::BasicLit(lit) if lit.value == "\".\"")
}

/// gogrep's non-strict literal match (`literalValue` in gogrep v0.5.0): an
/// integer `BasicLit` compares by its `strconv.ParseInt(lit, 0, 64)` value, so
/// `0x0` matches the pattern `0`. A negative pattern literal is
/// `UnaryExpr(SUB, lit)`, so `-1` matches `- 1` and `-0x1`. Nothing else
/// matches: not a named constant, a parenthesised literal, or `-(1)`. This is
/// narrower than "the expression's constant value": the rules are syntax.
fn gogrep_int_lit(expr: &Expr, want: i64) -> bool {
    fn lit_value(expr: &Expr) -> Option<i64> {
        let Expr::BasicLit(lit) = expr else {
            return None;
        };
        if lit.kind != Some(Token::INT) {
            return None;
        }
        let digits = lit.value.replace('_', "");
        let lower = digits.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("0x") {
            i64::from_str_radix(rest, 16).ok()
        } else if let Some(rest) = lower.strip_prefix("0o") {
            i64::from_str_radix(rest, 8).ok()
        } else if let Some(rest) = lower.strip_prefix("0b") {
            i64::from_str_radix(rest, 2).ok()
        } else if lower.len() > 1 && lower.starts_with('0') {
            i64::from_str_radix(&lower[1..], 8).ok()
        } else {
            lower.parse::<i64>().ok()
        }
    }
    if want >= 0 {
        return lit_value(expr) == Some(want);
    }
    match expr {
        Expr::UnaryExpr(u) if u.op == Token::SUB => lit_value(&u.x) == Some(-want),
        _ => false,
    }
}

/// ruleguard's `truncateText` with go-critic's `TruncateLen: 100`: a captured
/// node rendered into a **message** longer than 95 bytes keeps its first 47
/// and last 48 bytes around `<...>`. A suggestion (the fix text) is rendered
/// untruncated. The cut is by byte, as upstream's is.
fn ruleguard_truncate(text: &str) -> String {
    const MAX_LEN: usize = 100;
    const PLACEHOLDER: &str = "<...>";
    let bytes = text.as_bytes();
    if bytes.len() <= MAX_LEN - PLACEHOLDER.len() {
        return text.to_string();
    }
    let max = MAX_LEN - PLACEHOLDER.len();
    let left = max / 2;
    let right = max % 2 + left;
    let mut out = String::from_utf8_lossy(&bytes[..left]).into_owned();
    out.push_str(PLACEHOLDER);
    out.push_str(&String::from_utf8_lossy(&bytes[bytes.len() - right..]));
    out
}

/// A rule's called function written `pkg.F`, which gogrep compiles to a
/// package-resolved selector (`compileSymbol`): the selector's operand must be
/// a bare identifier — `(strings.Map)(…)` is a `ParenExpr` and never matches.
/// Which package the identifier names is left to the resolved call name.
fn is_bare_pkg_selector_call(call: &CallExpr) -> bool {
    matches!(call.fun.as_ref(), Expr::SelectorExpr(sel) if matches!(sel.x.as_ref(), Expr::Ident(_)))
}

/// `$x.Sel` in a rule argument where `$x` is written as a name (`unicode`,
/// `image`): gogrep compiles it as a plain identifier, so it matches the
/// **text** — `u.ToTitle` under `import u "unicode"` does not match, and a local
/// variable named `unicode` does.
fn is_ident_selector(expr: &Expr, x: &str, sel_name: &str) -> bool {
    matches!(expr, Expr::SelectorExpr(sel)
        if sel.sel.name == sel_name && matches!(sel.x.as_ref(), Expr::Ident(id) if id.name == x))
}

fn check_wrapper_func(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    // `Report("use … method in `$$`")`: `$$` is the whole match, as written,
    // truncated the way every ruleguard message capture is.
    let whole = |fallback: &str| ruleguard_truncate(&call_text(pass, call).unwrap_or_else(|| fallback.into()));
    // Method-style: x.Add(-1) / x.Truncate(0) — only on the concrete types
    // upstream wrapperFunc matches (`sync.WaitGroup`, `bytes.Buffer`).
    if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
        if sel.sel.name == "Add"
            && call.args.len() == 1
            && gogrep_int_lit(&call.args[0], -1)
            && type_is_sync_wait_group(pass, &sel.x)
        {
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!("use WaitGroup.Done method in `{}`", whole("Add(-1)")),
            );
            return;
        }
        if sel.sel.name == "Truncate"
            && call.args.len() == 1
            && gogrep_int_lit(&call.args[0], 0)
            && type_is_bytes_buffer(pass, &sel.x)
        {
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!("use Buffer.Reset method in `{}`", whole("Truncate(0)")),
            );
            return;
        }
    }
    if !is_bare_pkg_selector_call(call) {
        return;
    }
    match name {
        // `strings.SplitN($_, $_, -1)` is a general pattern upstream, but the
        // bytes twin is written `bytes.SplitN(b, []byte("."), -1)` — literal
        // identifiers, so it only ever fires on that exact spelling.
        "strings.SplitN" | "bytes.SplitN"
            if call.args.len() == 3
                && gogrep_int_lit(&call.args[2], -1)
                && (name == "strings.SplitN" || is_bytes_splitn_literal_form(call)) =>
        {
            let pkg = if name.starts_with("bytes") {
                "bytes"
            } else {
                "strings"
            };
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!("use {pkg}.Split method in `{}`", whole(&format!("{name}(..., -1)"))),
            );
        }
        "strings.Replace" | "bytes.Replace" if call.args.len() == 4 && gogrep_int_lit(&call.args[3], -1) => {
            let pkg = if name.starts_with("bytes") {
                "bytes"
            } else {
                "strings"
            };
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!("use {pkg}.ReplaceAll method in `{}`", whole(&format!("{name}(..., -1)"))),
            );
        }
        "http.HandlerFunc"
            if call.args.len() == 1
                && matches!(
                    call_qualified_name_of_expr(&call.args[0]).as_deref(),
                    Some("http.NotFound")
                ) =>
        {
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!(
                    "use http.NotFoundHandler method in `{}`",
                    whole("http.HandlerFunc(http.NotFound)")
                ),
            );
        }
        // `strings.Map(unicode.ToTitle, $_)`, and `bytes.Map` with ToUpper,
        // ToLower and ToTitle (upstream has no `strings.Map(unicode.ToUpper)`
        // or `ToLower` rule).
        "strings.Map" | "bytes.Map" if call.args.len() == 2 => {
            let (pkg, funcs): (&str, &[&str]) = if name == "strings.Map" {
                ("strings", &["ToTitle"])
            } else {
                ("bytes", &["ToUpper", "ToLower", "ToTitle"])
            };
            let Some(func) = funcs.iter().find(|f| is_ident_selector(&call.args[0], "unicode", f)) else {
                return;
            };
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!("use {pkg}.{func} method in `{}`", whole(&format!("{name}(unicode.{func}, ...)"))),
            );
        }
        // `draw.DrawMask($_, $_, $_, $_, nil, image.Point{}, $_)`.
        "image/draw.DrawMask"
            if call.args.len() == 7
                && matches!(&call.args[4], Expr::Ident(id) if id.name == "nil")
                && matches!(&call.args[5], Expr::CompositeLit(lit)
                    if lit.elts.is_empty()
                        && lit.ty.as_deref().is_some_and(|t| is_ident_selector(t, "image", "Point"))) =>
        {
            report(
                pending,
                call.fun.pos().0 as u32,
                "wrapperFunc",
                format!("use draw.Draw method in `{}`", whole("draw.DrawMask(...)")),
            );
        }
        _ => {}
    }
}

/// wrapperFunc's suggest-only rules on a comparison:
/// `strings.Index($s1, $s2) >= 0` and `… != -1` → `strings.Contains($s1, $s2)`,
/// likewise `IndexAny` → `ContainsAny`, `IndexRune` → `ContainsRune`, and the
/// `bytes` twins. The finding sits on the comparison and its fix replaces it.
fn check_wrapper_func_contains(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    let want = match bin.op {
        Token::GEQ => 0,
        Token::NEQ => -1,
        _ => return,
    };
    if !gogrep_int_lit(&bin.y, want) {
        return;
    }
    let Expr::CallExpr(call) = bin.x.as_ref() else {
        return;
    };
    if call.args.len() != 2 || call.ellipsis.is_valid() || !is_bare_pkg_selector_call(call) {
        return;
    }
    let Some(name) = CallName::new(call).get(pass).map(str::to_string) else {
        return;
    };
    let (pkg, func) = match name.as_str() {
        "strings.Index" => ("strings", "Contains"),
        "strings.IndexAny" => ("strings", "ContainsAny"),
        "strings.IndexRune" => ("strings", "ContainsRune"),
        "bytes.Index" => ("bytes", "Contains"),
        "bytes.IndexAny" => ("bytes", "ContainsAny"),
        "bytes.IndexRune" => ("bytes", "ContainsRune"),
        _ => return,
    };
    let (Some(a), Some(b)) = (rule_text(pass, &call.args[0]), rule_text(pass, &call.args[1])) else {
        return;
    };
    report_fix(
        pending,
        bin.x.pos().0 as u32,
        "wrapperFunc",
        format!("suggestion: {pkg}.{func}({}, {})", ruleguard_truncate(&a), ruleguard_truncate(&b)),
        bin.x.pos().0 as u32,
        bin.y.end().0 as u32,
        format!("{pkg}.{func}({a}, {b})"),
    );
}

/// gogrep's capture equality (`equalNodes` → go-toolsmith `astequal.Expr`):
/// structural, positions ignored, parentheses kept. A form this does not
/// spell out compares unequal, which can only drop a match.
fn astequal_expr(a: &Expr, b: &Expr) -> bool {
    let opt = |a: &Option<Box<Expr>>, b: &Option<Box<Expr>>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => astequal_expr(a, b),
        _ => false,
    };
    match (a, b) {
        (Expr::Ident(x), Expr::Ident(y)) => x.name == y.name,
        (Expr::BasicLit(x), Expr::BasicLit(y)) => x.kind == y.kind && x.value == y.value,
        (Expr::SelectorExpr(x), Expr::SelectorExpr(y)) => {
            x.sel.name == y.sel.name && astequal_expr(&x.x, &y.x)
        }
        (Expr::ParenExpr(x), Expr::ParenExpr(y)) => astequal_expr(&x.x, &y.x),
        (Expr::StarExpr(x), Expr::StarExpr(y)) => astequal_expr(&x.x, &y.x),
        (Expr::UnaryExpr(x), Expr::UnaryExpr(y)) => x.op == y.op && astequal_expr(&x.x, &y.x),
        (Expr::BinaryExpr(x), Expr::BinaryExpr(y)) => {
            x.op == y.op && astequal_expr(&x.x, &y.x) && astequal_expr(&x.y, &y.y)
        }
        (Expr::CallExpr(x), Expr::CallExpr(y)) => {
            x.ellipsis.is_valid() == y.ellipsis.is_valid()
                && x.args.len() == y.args.len()
                && astequal_expr(&x.fun, &y.fun)
                && x.args.iter().zip(&y.args).all(|(a, b)| astequal_expr(a, b))
        }
        (Expr::IndexExpr(x), Expr::IndexExpr(y)) => {
            astequal_expr(&x.x, &y.x) && astequal_expr(&x.index, &y.index)
        }
        (Expr::SliceExpr(x), Expr::SliceExpr(y)) => {
            x.slice3 == y.slice3
                && astequal_expr(&x.x, &y.x)
                && opt(&x.low, &y.low)
                && opt(&x.high, &y.high)
                && opt(&x.max, &y.max)
        }
        (Expr::TypeAssertExpr(x), Expr::TypeAssertExpr(y)) => {
            astequal_expr(&x.x, &y.x) && opt(&x.ty, &y.ty)
        }
        _ => false,
    }
}

/// What `$i := strings.Index($s, $sep)` captured.
struct CutIndex<'a> {
    i: &'a Expr,
    s: &'a Expr,
    sep: &'a Expr,
}

/// `$i := strings.Index($s, $sep)`: a one-to-one `:=` whose right side is a
/// two-argument, non-variadic call to `strings.Index` written `pkg.Index`.
fn cut_index_stmt<'a>(pass: &Pass<'_>, stmt: &'a Stmt) -> Option<CutIndex<'a>> {
    let Stmt::AssignStmt(a) = stmt else {
        return None;
    };
    if a.tok != Some(Token::DEFINE) || a.lhs.len() != 1 || a.rhs.len() != 1 {
        return None;
    }
    let Expr::CallExpr(call) = &a.rhs[0] else {
        return None;
    };
    if call.args.len() != 2 || call.ellipsis.is_valid() || !is_bare_pkg_selector_call(call) {
        return None;
    }
    if CallName::new(call).get(pass) != Some("strings.Index") {
        return None;
    }
    Some(CutIndex { i: &a.lhs[0], s: &call.args[0], sep: &call.args[1] })
}

/// `$s[:$i]`.
fn is_cut_head(e: &Expr, ix: &CutIndex<'_>) -> bool {
    matches!(e, Expr::SliceExpr(se)
        if se.low.is_none() && !se.slice3
            && se.high.as_deref().is_some_and(|h| astequal_expr(h, ix.i))
            && astequal_expr(&se.x, ix.s))
}

/// `$s[$i+1:]`.
fn is_cut_tail(e: &Expr, ix: &CutIndex<'_>) -> bool {
    matches!(e, Expr::SliceExpr(se)
        if se.high.is_none() && !se.slice3
            && astequal_expr(&se.x, ix.s)
            && matches!(se.low.as_deref(), Some(Expr::BinaryExpr(b))
                if b.op == Token::ADD && astequal_expr(&b.x, ix.i) && gogrep_int_lit(&b.y, 1)))
}

/// `$x, $y = $s[:$i], $s[$i+1:]` → `($x, $y)`.
fn cut_tuple_assign<'a>(stmt: &'a Stmt, ix: &CutIndex<'_>) -> Option<(&'a Expr, &'a Expr)> {
    let Stmt::AssignStmt(a) = stmt else {
        return None;
    };
    if a.tok != Some(Token::ASSIGN) || a.lhs.len() != 2 || a.rhs.len() != 2 {
        return None;
    }
    (is_cut_head(&a.rhs[0], ix) && is_cut_tail(&a.rhs[1], ix)).then(|| (&a.lhs[0], &a.lhs[1]))
}

/// `$x = $s[:$i]` (`head`) or `$y = $s[$i+1:]` (`!head`) → the left side.
fn cut_single_assign<'a>(stmt: &'a Stmt, ix: &CutIndex<'_>, head: bool) -> Option<&'a Expr> {
    let Stmt::AssignStmt(a) = stmt else {
        return None;
    };
    if a.tok != Some(Token::ASSIGN) || a.lhs.len() != 1 || a.rhs.len() != 1 {
        return None;
    }
    let ok = if head {
        is_cut_head(&a.rhs[0], ix)
    } else {
        is_cut_tail(&a.rhs[0], ix)
    };
    ok.then(|| &a.lhs[0])
}

/// The `$*_; $x, $y = …` and `$*_; $x = …; $*_; $y = …` tails of the Cut rules,
/// searched in `stmts` the way gogrep's backtracking list matcher does: every
/// `$*_` tries the fewest statements first, so the answer is the
/// lexicographically first `(x index, y index)`. Returns the two captures and
/// the index of the last matched statement.
fn cut_tail_match<'a>(
    stmts: &'a [Stmt],
    ix: &CutIndex<'_>,
    tuple: bool,
) -> Option<(&'a Expr, &'a Expr, usize)> {
    if tuple {
        return stmts
            .iter()
            .enumerate()
            .find_map(|(e, st)| cut_tuple_assign(st, ix).map(|(x, y)| (x, y, e)));
    }
    for (e1, st) in stmts.iter().enumerate() {
        let Some(x) = cut_single_assign(st, ix, true) else {
            continue;
        };
        if let Some((e2, y)) = stmts
            .iter()
            .enumerate()
            .skip(e1 + 1)
            .find_map(|(e2, st)| cut_single_assign(st, ix, false).map(|y| (e2, y)))
        {
            return Some((x, y, e2));
        }
    }
    None
}

/// `m.GoVersion().GreaterEqThan("1.18")`: an unknown version passes
/// (ruleguard's `GoVersion.IsAny`).
fn gocritic_go_at_least_118(pass: &Pass<'_>) -> bool {
    let v = gocritic_go_version(pass);
    v.is_empty() || code::version_compare(&v, "go1.18") >= 0
}

/// wrapperFunc's first `strings.Cut` rule, on a statement list (a block, a
/// `case` or a `select` clause body):
///
/// ```go
/// m.Match(`$i := strings.Index($s, $sep); $*_; $x, $y = $s[:$i], $s[$i+1:]`,
///     `$i := strings.Index($s, $sep); $*_; $x = $s[:$i]; $*_; $y = $s[$i+1:]`).
///     Where(m.GoVersion().GreaterEqThan("1.18")).
///     Suggest("$x, $y, _ = strings.Cut($s, $sep)")
/// ```
///
/// Each alternative is its own rule, and a statement-list rule reports every
/// match in the list: gogrep's `walkNodeSlice` resumes after the last
/// statement of a match. The match is the statement range, so the finding sits
/// on the `:=` and the fix replaces everything through the last assignment —
/// the statements in between included, as upstream's does.
fn check_wrapper_func_cut_list(pass: &Pass<'_>, stmts: &[Stmt], pending: &mut Pending) {
    if !stmts.iter().any(|s| matches!(s, Stmt::AssignStmt(a) if a.tok == Some(Token::DEFINE))) {
        return;
    }
    // ruleguard runs `Where` only on a match; so does this (the version lookup
    // is not free, and nearly every block has a `:=`).
    let go_ok = std::cell::OnceCell::new();
    for tuple in [true, false] {
        let mut from = 0;
        while from < stmts.len() {
            let found = (from..stmts.len()).find_map(|start| {
                let ix = cut_index_stmt(pass, &stmts[start])?;
                let (x, y, e) = cut_tail_match(&stmts[start + 1..], &ix, tuple)?;
                Some((start, start + 1 + e, ix, x, y))
            });
            let Some((start, last, ix, x, y)) = found else {
                break;
            };
            if !*go_ok.get_or_init(|| gocritic_go_at_least_118(pass)) {
                return;
            }
            let texts = [x, y, ix.s, ix.sep].map(|e| rule_text(pass, e));
            if let [Some(x), Some(y), Some(s), Some(sep)] = texts {
                let t = ruleguard_truncate;
                report_fix(
                    pending,
                    stmts[start].pos().0 as u32,
                    "wrapperFunc",
                    format!("suggestion: {}, {}, _ = strings.Cut({}, {})", t(&x), t(&y), t(&s), t(&sep)),
                    stmts[start].pos().0 as u32,
                    stmts[last].end().0 as u32,
                    format!("{x}, {y}, _ = strings.Cut({s}, {sep})"),
                );
            }
            from = last + 1;
        }
    }
}

/// wrapperFunc's second `strings.Cut` rule, on an `if` with no `else`:
///
/// ```go
/// `if $i := strings.Index($s, $sep); $i != -1 { $*_; $x, $y = $s[:$i], $s[$i+1:]; $*_ }`
/// `if $i := strings.Index($s, $sep); $i != -1 { $*_; $x = $s[:$i]; $*_; $y = $s[$i+1:]; $*_ }`
/// // and the same two with `$i >= 0`
/// Suggest("if $x, $y, ok = strings.Cut($s, $sep); ok { ... }")
/// ```
///
/// The fix replaces the whole `if` with that text, `{ ... }` and all.
fn check_wrapper_func_cut_if(pass: &Pass<'_>, stmt: &IfStmt, pending: &mut Pending) {
    if stmt.else_.is_some() {
        return;
    }
    let Some(init) = stmt.init.as_deref() else {
        return;
    };
    let Some(ix) = cut_index_stmt(pass, init) else {
        return;
    };
    let Expr::BinaryExpr(cond) = &stmt.cond else {
        return;
    };
    let cond_ok = match cond.op {
        Token::NEQ => gogrep_int_lit(&cond.y, -1),
        Token::GEQ => gogrep_int_lit(&cond.y, 0),
        _ => false,
    };
    if !cond_ok || !astequal_expr(&cond.x, ix.i) {
        return;
    }
    let Some((x, y, _)) = cut_tail_match(&stmt.body.list, &ix, true)
        .or_else(|| cut_tail_match(&stmt.body.list, &ix, false))
    else {
        return;
    };
    if !gocritic_go_at_least_118(pass) {
        return;
    }
    let texts = [x, y, ix.s, ix.sep].map(|e| rule_text(pass, e));
    let [Some(x), Some(y), Some(s), Some(sep)] = texts else {
        return;
    };
    let t = ruleguard_truncate;
    report_fix(
        pending,
        stmt.if_.0 as u32,
        "wrapperFunc",
        format!("suggestion: if {}, {}, ok = strings.Cut({}, {}); ok {{ ... }}", t(&x), t(&y), t(&s), t(&sep)),
        stmt.if_.0 as u32,
        stmt.body.rbrace.0 as u32 + 1,
        format!("if {x}, {y}, ok = strings.Cut({s}, {sep}); ok {{ ... }}"),
    );
}

fn call_qualified_name_of_expr(expr: &Expr) -> Option<String> {
    match expr {
        Expr::SelectorExpr(sel) => {
            let x = expr_text(&sel.x)?;
            Some(format!("{x}.{}", sel.sel.name))
        }
        Expr::Ident(id) => Some(id.name.clone()),
        _ => None,
    }
}

fn check_arg_order(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    if call.args.len() < 2 {
        return;
    }
    let Some(name) = name.get(pass) else {
        return;
    };
    let watch = matches!(
        name,
        "strings.HasPrefix"
            | "bytes.HasPrefix"
            | "strings.HasSuffix"
            | "bytes.HasSuffix"
            | "strings.Contains"
            | "bytes.Contains"
            | "strings.TrimPrefix"
            | "bytes.TrimPrefix"
            | "strings.TrimSuffix"
            | "bytes.TrimSuffix"
            | "strings.Split"
            | "bytes.Split"
    );
    if !watch {
        return;
    }
    let lit = &call.args[0];
    let s = &call.args[1];
    // First arg is const string/bytes, second is not const, and first is not Ident.
    if matches!(lit, Expr::Ident(_)) {
        return;
    }
    // `Where((m["lit"].Const || m["lit"].ConstSlice) &&
    //     !(m["s"].Const || m["s"].ConstSlice) && !m["lit"].Node.Is(`Ident`))`.
    let constish = |e: &Expr| is_const_value(pass, e) || is_constant_slice(pass, e);
    if !constish(lit) || constish(s) {
        return;
    }
    // `Report("$lit and $s arguments order looks reversed")` — a ruleguard
    // template, and ruleguard renders a captured node with `nodeText`, which is
    // `src[n.Pos():n.End()]`: **the bytes as written**, falling back to
    // `go/printer` only when the offsets are out of range. `expr_text` is a
    // re-render, so `cookiePath+"/"` came back as `cookiePath + "/"` and the
    // message differed from upstream's by two spaces (photoprism's
    // `internal/auth/oidc/redirect_url_test.go:47`, which showed up as one
    // finding on each side rather than as a match).
    let Some(lit_t) = rule_msg(pass, lit) else {
        return;
    };
    let Some(s_t) = rule_msg(pass, s) else {
        return;
    };
    report(
        pending,
        call.fun.pos().0 as u32,
        "argOrder",
        format!("{lit_t} and {s_t} arguments order looks reversed"),
    );
}

/// Is `expr`'s type an array (not a slice)?
///
/// `appendAssign`'s scratch-storage exception, which upstream spells
/// `c.ctx.TypeOf(y.X).(*types.Array)`. Unaliased first, the way every other
/// type test here is: a `type Buf = [8]byte` alias is still an array.
fn is_array_typed(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    matches!(artifacts.types.get(typ), TypeData::Array(_))
}

fn type_of(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    let info = pass.types_info()?;
    Some(info.types.get(&expr.id())?.typ)
}

fn types_identical(pass: &Pass<'_>, a: TypeId, b: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut types = artifacts.types.clone();
    api_identical(&mut types, &artifacts.objects, &artifacts.packages, a, b)
}

thread_local! {
    /// `type_implements` answers for the package currently being linted.
    ///
    /// `api_implements` takes `&mut TypeArena` — computing a method set can
    /// intern — so the only way to ask it a question without disturbing the
    /// package's own arena is to hand it a copy. That copy was being made *per
    /// call*, and `implements_error` is asked once per candidate node, which
    /// put `TypeArena::clone` at 1.29s of self CPU on prometheus `./...` —
    /// the largest single entry in the profile, before counting the memmove,
    /// the allocator traffic and the `Vec<TypeData>` drop it drags with it.
    ///
    /// The answer is a pure function of `(v, iface)` within one package, so
    /// memoizing collapses it to one clone per distinct pair. Keyed by
    /// `Package::id`: a `TypeId` indexes its own package's arena, and a rayon
    /// worker moves between packages, so an unkeyed cache would answer about a
    /// different type of the same number.
    static IMPLEMENTS_MEMO: std::cell::RefCell<(String, HashMap<(TypeId, TypeId), bool>)> =
        std::cell::RefCell::new((String::new(), HashMap::new()));
}

fn type_implements(pass: &Pass<'_>, v: TypeId, iface: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let pkg_id = pass.pkg().id.as_str();
    let hit = IMPLEMENTS_MEMO.with(|m| {
        let m = m.borrow();
        if m.0 != pkg_id {
            return None;
        }
        m.1.get(&(v, iface)).copied()
    });
    if let Some(hit) = hit {
        return hit;
    }
    let mut types = artifacts.types.clone();
    let answer = api_implements(
        &mut types,
        &artifacts.objects,
        &artifacts.packages,
        v,
        iface,
    );
    IMPLEMENTS_MEMO.with(|m| {
        let mut m = m.borrow_mut();
        if m.0 != pkg_id {
            m.0 = pkg_id.to_string();
            m.1.clear();
        }
        m.1.insert((v, iface), answer);
    });
    answer
}

fn type_is_interface(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    is_interface(&artifacts.types, typ)
}

fn check_case_order(pass: &Pass<'_>, stmt: &TypeSwitchStmt, pending: &mut Pending) {
    // DEFERRED: expression-switch overlapping ranges (upstream TODO).
    struct IfaceSeen {
        node_text: String,
        typ: TypeId,
    }
    let mut ifaces: Vec<IfaceSeen> = Vec::new();
    for clause in &stmt.body.list {
        let Stmt::CaseClause(cc) = clause else {
            continue;
        };
        for x in &cc.list {
            let Some(typ) = type_of(pass, x) else {
                let concrete = node_text(pass, x).unwrap_or_else(|| "?".into());
                report(
                    pending,
                    cc.case.0 as u32,
                    "caseOrder",
                    format!("type is not defined {concrete}"),
                );
                return;
            };
            for iface in &ifaces {
                if type_implements(pass, typ, iface.typ) {
                    let concrete = node_text(pass, x).unwrap_or_else(|| "?".into());
                    report(
                        pending,
                        cc.case.0 as u32,
                        "caseOrder",
                        format!(
                            "case {concrete} must go before the {} case",
                            iface.node_text
                        ),
                    );
                    break;
                }
            }
            if type_is_interface(pass, typ) {
                ifaces.push(IfaceSeen {
                    node_text: node_text(pass, x).unwrap_or_else(|| "?".into()),
                    typ,
                });
            }
        }
    }
}

fn check_sloppy_type_assert(
    pass: &Pass<'_>,
    assert: &TypeAssertExpr,
    pending: &mut Pending,
) {
    if assert.ty.is_none() {
        return;
    }
    let info = match pass.types_info() {
        Some(i) => i,
        None => return,
    };
    let Some(to_tav) = info.types.get(&assert.id) else {
        // Fall back to the asserted type expression.
        let Some(ty_expr) = assert.ty.as_ref() else {
            return;
        };
        let Some(to_type) = type_of(pass, ty_expr) else {
            return;
        };
        let Some(from_type) = type_of(pass, &assert.x) else {
            return;
        };
        if types_identical(pass, to_type, from_type) {
            report(
                pending,
                assert.x.pos().0 as u32,
                "sloppyTypeAssert",
                "type assertion from/to types are identical",
            );
        }
        return;
    };
    let Some(from_type) = type_of(pass, &assert.x) else {
        return;
    };
    if types_identical(pass, to_tav.typ, from_type) {
        report(
            pending,
            assert.x.pos().0 as u32,
            "sloppyTypeAssert",
            "type assertion from/to types are identical",
        );
    }
}

fn codegen_bad_comment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let patterns = [
            r"this (?:file|code) (?:was|is) auto(?:matically)? generated",
            r"this (?:file|code) (?:was|is) generated automatically",
            r"this (?:file|code) (?:was|is) generated by",
            r"this (?:file|code) (?:was|is) (?:auto(?:matically)? )?generated",
            r"this (?:file|code) (?:was|is) generated",
            r"code in this file (?:was|is) auto(?:matically)? generated",
            r"generated (?:file|code) - do not edit",
        ];
        Regex::new(&format!("(?i){}", patterns.join("|"))).expect("codegenComment RE")
    })
}

fn comment_fmt_key_value_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^//[\w-]+:.*$").expect("commentFormatting key:value RE"))
}

const COMMENT_FMT_PARTS: &[&str] = &[
    "//go:generate ",
    "//line /",
    "//nolint ",
    "//noinspection ",
    "//region",
    "//endregion",
    "//<editor-fold",
    "//</editor-fold",
    "//export ",
    "///",
    "//+",
    "//#",
    "//-",
    "//!",
];

/// `astwalk.visitCommentGroups`: a block comment is handed to the visitor on
/// its own, and it splits the run of line comments around it.
///
/// Every checker built on `WalkerForComment` / `WalkerForLocalComment` sees
/// groups shaped this way, and `commentFormatting` opens by returning when the
/// group's first comment starts with `/*` — so a block comment is *never* one
/// of its findings, not even when a line comment sits directly above it in the
/// same group. dapr's `tests/apps/service_invocation` writes exactly that.
fn split_comment_groups(cg: &CommentGroup) -> Vec<CommentGroup> {
    let mut out = Vec::new();
    let mut run: Vec<guff::ast::Comment> = Vec::new();
    for comment in &cg.list {
        if comment.text.starts_with("/*") {
            if !run.is_empty() {
                out.push(CommentGroup {
                    list: std::mem::take(&mut run),
                });
            }
            out.push(CommentGroup {
                list: vec![comment.clone()],
            });
        } else {
            run.push(comment.clone());
        }
    }
    if !run.is_empty() {
        out.push(CommentGroup { list: run });
    }
    out
}

fn check_comment_formatting(cg: &CommentGroup, pending: &mut Pending) {
    if cg.list.first().is_some_and(|c| c.text.starts_with("/*")) {
        return;
    }
    'outer: for comment in &cg.list {
        let text = comment.text.as_str();
        if text.len() <= "// ".len() {
            continue;
        }
        for p in COMMENT_FMT_PARTS {
            // Prefixes are ASCII; compare via bytes so a multi-byte char in
            // `text` cannot panic on a mid-codepoint slice (`text[..p.len()]`).
            if text.len() >= p.len()
                && text.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes())
            {
                continue 'outer;
            }
        }
        if text.eq_ignore_ascii_case("//nolint") {
            continue;
        }
        if comment_fmt_key_value_re().is_match(text) {
            continue;
        }
        let rest = &text["//".len()..];
        let Some(r) = rest.chars().next() else {
            continue;
        };
        if matches!(r, '+' | '-' | '#' | '!') || r.is_whitespace() {
            continue;
        }
        // `strings.Replace(comment.Text, "//", "// ", 1)` over the whole
        // comment: the first `//` only, so `//go:build`-shaped text that got
        // this far keeps its later slashes.
        report_fix(
            pending,
            comment.slash.0 as u32,
            "commentFormatting",
            "put a space between `//` and comment text",
            comment.slash.0 as u32,
            comment.end().0 as u32,
            text.replacen("//", "// ", 1),
        );
        return;
    }
}

const DEPRECATED_PREFIX: &str = "Deprecated: ";

fn deprecated_common_patterns() -> &'static [&'static str] {
    &[
        "this type is deprecated",
        "this function is deprecated",
        "[[deprecated]]",
        "note: deprecated",
        "deprecated in",
        "deprecated. use",
        "deprecated! use",
        "deprecated use",
    ]
}

fn deprecated_common_typos() -> &'static [&'static str] {
    &[
        "DPRECATED: ",
        "DERECATED: ",
        "DEPECATED: ",
        "DEPEKATED: ",
        "DEPRCATED: ",
        "DEPREATED: ",
        "DEPRECTED: ",
        "DEPRECAED: ",
        "DEPRECATD: ",
        "DEPRECATE: ",
        "DERPECATE: ",
        "DERPECATED: ",
        "DEPREACTED: ",
    ]
}

fn check_deprecated_comment(doc: &CommentGroup, pending: &mut Pending) {
    let mut prev = String::new();
    for comment in &doc.list {
        if comment.text.starts_with("/*") {
            continue;
        }
        let raw_line = comment.text.strip_prefix("//").unwrap_or(&comment.text);
        let l = raw_line.trim();
        if raw_line.len() < DEPRECATED_PREFIX.len() {
            prev = l.to_string();
            continue;
        }
        let upcase = l.to_uppercase();
        if upcase.starts_with("DEPRECATED: ") && !l.starts_with(DEPRECATED_PREFIX) {
            let prefix = l
                .get(..DEPRECATED_PREFIX.len())
                .unwrap_or(DEPRECATED_PREFIX);
            report(
                pending,
                comment.slash.0 as u32,
                "deprecatedComment",
                format!("use `Deprecated: ` (note the casing) instead of `{prefix}`"),
            );
            return;
        }
        if l.starts_with("Deprecated, ") {
            report(
                pending,
                comment.slash.0 as u32,
                "deprecatedComment",
                "use `:` instead of `,` in `Deprecated, `",
            );
            return;
        }
        for pat in deprecated_common_patterns() {
            if l.get(..pat.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(pat))
            {
                report(
                    pending,
                    comment.slash.0 as u32,
                    "deprecatedComment",
                    "the proper format is `Deprecated: <text>`",
                );
                return;
            }
        }
        for typo in deprecated_common_typos() {
            if upcase.starts_with(typo) {
                let word = l.split(':').next().unwrap_or(l);
                report(
                    pending,
                    comment.slash.0 as u32,
                    "deprecatedComment",
                    format!("typo in `{word}`; should be `Deprecated`"),
                );
                return;
            }
        }
        if l.starts_with(DEPRECATED_PREFIX) && !prev.is_empty() {
            report(pending, comment.slash.0 as u32, "deprecatedComment", "`Deprecated: ` notices should be in a dedicated paragraph, separated from the rest");
            return;
        }
        prev = l.to_string();
    }
}

fn check_codegen_comment(doc: &CommentGroup, pending: &mut Pending) {
    let re = codegen_bad_comment_re();
    for comment in &doc.list {
        if re.is_match(&comment.text) {
            report(
                pending,
                comment.slash.0 as u32,
                "codegenComment",
                "comment should match `Code generated .* DO NOT EDIT.` regexp",
            );
            return;
        }
    }
}

/// How the comment checks re-parse a file: [`COMMENTS_ONLY`] without the
/// post-parse node-id stamp.
///
/// The ids exist for the type checker's `Info` maps. A re-parse never reaches
/// the checker, so its ids are fresh numbers no map holds, and none of the
/// eight checks in `run_comment_checks` (nor `declaration_docs` and
/// `function_for_local_comment`) keys anything on a node id or reads
/// `File.imports` (which the stamp rebuilds) — they read positions and comment
/// text. The stamp was ~0.65% of the CPU of prometheus `./...` (PERF_TASKS_V9
/// §V9-33). Identifiers are still stamped inline by the parser.
///
/// Do not reuse this mode for a re-parse whose reader collects ids into a set
/// (revive's rules do): every unstamped expression shares id 0.
const COMMENT_REPARSE_MODE: Mode = Mode(COMMENTS_ONLY.0 | SKIP_STAMP_NODE_IDS.0);

/// `cached` is the package's already-read source bytes; re-opening the file the
/// type-checker just read makes the kernel do the work twice (PERF_TASKS_V3
/// V1-4).
fn reparse_with_comments(
    path: &Path,
    cached: Option<&[u8]>,
    mode: Mode,
) -> Option<(Arc<FileSet>, File)> {
    let owned;
    let src: &[u8] = match cached {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let name = path.file_name()?.to_str()?;
    let fset = FileSet::new();
    let file = parse_file(&fset, name, src, mode).ok()?;
    Some((fset, file))
}

/// [`COMMENT_REPARSE_MODE`] that also skips function bodies, for the checks
/// that read only the file doc, top-level declaration docs and the import
/// block (`declaration_docs` never enters a body). Comments inside a skipped
/// body are absent from `File.comments`, so a check that reads every comment
/// group takes them from [`scan_comment_groups`] instead.
const DECL_REPARSE_MODE: Mode = Mode(COMMENT_REPARSE_MODE.0 | SKIP_FUNC_BODIES.0);

/// The file's comments grouped exactly as go/parser groups them into
/// `File.Comments`, by scanning instead of parsing (PERF_TASKS_V9 §V9-50).
///
/// The token stream is the parser's own (same scanner, same mode), and the
/// grouping is `Parser::next`'s: a comment on the line of the previous token
/// opens a group that takes only comments starting on the line the group has
/// reached (`consume_comment_group(0)`); any other group takes comments
/// starting at most one line after it (`consume_comment_group(1)`); any token
/// ends a group. Only a `/*` comment can span lines.
///
/// Positions are in a private one-file `FileSet` built the way `parse_file`
/// builds it, so they equal a [`reparse_with_comments`] of the same bytes and
/// map back through the same `remap_reparsed_pos`.
fn scan_comment_groups(
    path: &Path,
    cached: Option<&[u8]>,
) -> Option<(Arc<FileSet>, Vec<CommentGroup>)> {
    let owned;
    let src: &[u8] = match cached {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let name = path.file_name()?.to_str()?;
    let fset = FileSet::new();
    let sfile = fset.add_file(name, -1, src.len() as i64);
    let mut groups: Vec<CommentGroup> = Vec::new();
    let mut slack = 1i64; // 0 for a group opened on the previous token's line
    let mut end_line = 0i64; // where the last group's last comment ends
    let mut last: Option<usize> = None; // offset of the previous comment
    // The comment tokens alone, with the offset of the token before each
    // (PERF_TASKS_V9 §V9-101); they also fill `sfile`'s line table.
    for c in guff::scanner::comment_tokens(Some(&sfile), src) {
        // The last group can still grow when no token came after its last
        // comment.
        let open = last.is_some_and(|l| c.prev_tok.is_none_or(|p| p < l));
        let pos = sfile.pos(c.offset as i64);
        let start = sfile.line_for(pos, false);
        if !(open && start <= end_line + slack) {
            // The previous token's line is needed only when a group opens; a
            // line lookup is a binary search, so resolve it only here.
            let prev_line =
                c.prev_tok.map_or(0, |p| sfile.line_for(sfile.pos(p as i64), false));
            slack = if start == prev_line { 0 } else { 1 };
            groups.push(CommentGroup { list: Vec::new() });
        }
        end_line = start;
        if c.text.as_bytes().get(1) == Some(&b'*') {
            end_line += c.text.bytes().filter(|b| *b == b'\n').count() as i64;
        }
        groups.last_mut()?.list.push(guff::ast::Comment { slash: pos, text: c.text });
        last = Some(c.offset);
    }
    Some((fset, groups))
}

/// `astwalk.WalkerForDocComment`'s file walk: every doc comment attached to a
/// declaration.
///
/// The list is longer than "the things at the top level". A `const (…)` block
/// is one `GenDecl` whose specs each carry their own doc, and a struct's fields
/// carry theirs — upstream reaches all of them, and reaching only the two
/// outermost was seven of Tekton pipeline's thirteen diffs (six `Deprecated: `
/// notices on grouped constants and struct fields that guff never saw, and one
/// `//nolint:gocritic` it therefore called unused).
///
/// The **package doc comment is not in the list**, and that is upstream's
/// walk, not an omission: it starts at `f.Decls`. guff used to include it and
/// reported a package comment no tool else does.
fn declaration_docs(file: &File) -> Vec<&CommentGroup> {
    // go/parser gives an unparenthesised `var x int` its doc on the `GenDecl`
    // and leaves the single `ValueSpec`'s doc nil; guff's parser puts it on
    // both, so without deduplication the notice on such a declaration is
    // reported twice. The group's own position identifies it — two
    // declarations cannot share one.
    fn push<'a>(out: &mut Vec<&'a CommentGroup>, doc: Option<&'a CommentGroup>) {
        let Some(doc) = doc else { return };
        let at = doc.list.first().map(|c| c.slash);
        if at.is_some() && out.iter().any(|d| d.list.first().map(|c| c.slash) == at) {
            return;
        }
        out.push(doc);
    }

    let mut out: Vec<&CommentGroup> = Vec::new();
    for decl in &file.decls {
        match decl {
            Decl::GenDecl(g) => {
                push(&mut out, g.doc.as_ref());
                for spec in &g.specs {
                    match spec {
                        Spec::ImportSpec(sp) => push(&mut out, sp.doc.as_ref()),
                        Spec::ValueSpec(sp) => push(&mut out, sp.doc.as_ref()),
                        Spec::TypeSpec(sp) => {
                            push(&mut out, sp.doc.as_ref());
                            // Upstream inspects the spec's *type* for `Field`
                            // nodes, so this reaches struct fields and
                            // interface methods at any nesting depth — but only
                            // under a named type. A field of an anonymous
                            // struct in `var x = struct{…}{}` is never visited,
                            // and neither is a documented parameter.
                            let mut fields: Vec<&CommentGroup> = Vec::new();
                            walk::inspect(walk::expr_ref(&sp.ty), |n| {
                                if let Some(NodeRef::Field(f)) = n {
                                    if let Some(doc) = f.doc.as_ref() {
                                        fields.push(doc);
                                    }
                                }
                                true
                            });
                            for doc in fields {
                                push(&mut out, Some(doc));
                            }
                        }
                    }
                }
            }
            Decl::FuncDecl(f) => push(&mut out, f.doc.as_ref()),
            Decl::BadDecl(_) => {}
        }
    }
    out
}

fn run_comment_checks(
    pass: &Pass<'_>,
    set: &CheckSet,
    params: &crate::GocriticCheckSettings,
    pending: &mut Pending,
) {
    let need_codegen = enabled(set, "codegenComment");
    let need_fmt = enabled(set, "commentFormatting");
    let need_depr = enabled(set, "deprecatedComment");
    let need_commented_code = enabled(set, "commentedOutCode");
    let need_commented_import = enabled(set, "commentedOutImport");
    let need_todo = enabled(set, "todoCommentWithoutDetail");
    let need_doc_stub = enabled(set, "docStub");
    let need_why_nolint = enabled(set, "whyNoLint");
    if !need_codegen
        && !need_fmt
        && !need_depr
        && !need_commented_code
        && !need_commented_import
        && !need_todo
        && !need_doc_stub
        && !need_why_nolint
    {
        return;
    }

    // What each check reads decides how much of the file is rebuilt
    // (PERF_TASKS_V9 §V9-50):
    // - commentedOutCode and docStub walk function bodies → the full re-parse;
    // - codegenComment, deprecatedComment and commentedOutImport read only the
    //   file doc, top-level declaration docs and the import block → a re-parse
    //   that skips function bodies (godot's `DECL_SCOPE_MODE` does the same),
    //   with positions mapped through a scan's FileSet (see below);
    // - commentFormatting, todoCommentWithoutDetail and whyNoLint read only the
    //   comment groups → scanned, not parsed, when no full re-parse exists.
    let need_full = need_commented_code || need_doc_stub;
    let need_decls = need_codegen || need_depr || need_commented_import;
    let need_groups = need_fmt || need_todo || need_why_nolint;

    let paths: Vec<_> = pass.pkg().compiled_go_files.clone();
    let n = pass.files().len();
    for i in 0..n {
        let file = &pass.files()[i];
        let Some(path) = paths.get(i) else {
            continue;
        };
        let src = pass.pkg().source_bytes(i);
        let reparsed = if need_full {
            reparse_with_comments(path, src, COMMENT_REPARSE_MODE)
        } else if need_decls {
            reparse_with_comments(path, src, DECL_REPARSE_MODE)
        } else {
            None
        };
        let (re_fset, parsed) = match reparsed {
            Some((fs, f)) if need_full => (fs, f),
            Some((_, mut f)) => {
                // The decl-scope parse skips bodies byte by byte, so it does
                // not keep their comments; the scan sees every token, as the
                // full parse does. Its one-file FileSet has the same base, so
                // the parse's positions are valid in it, and
                // `remap_reparsed_pos` maps them by byte offset.
                let Some((scan_fset, groups)) = scan_comment_groups(path, src) else {
                    continue;
                };
                if need_groups {
                    f.comments = groups;
                }
                (scan_fset, f)
            }
            None if need_full || need_decls => continue,
            None => {
                let Some((fs, groups)) = scan_comment_groups(path, src) else {
                    continue;
                };
                // Only `parsed.comments` is read on this path.
                (fs, File { comments: groups, ..File::default() })
            }
        };

        if need_codegen {
            if let Some(doc) = &parsed.doc {
                let mut local = Vec::new();
                check_codegen_comment(doc, &mut local);
                for (pos, msg, edit) in local {
                    // pos is from the re-parse FileSet; remap by offset.
                    if let Some(mapped) = code::remap_reparsed_pos(pass.fset(), file.pos(), &re_fset, Pos(pos as i64))
                        .map(|p| p.0 as u32) {
                        let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                        pending.push((mapped, msg, edit));
                    }
                }
            }
        }

        if need_fmt {
            for raw in &parsed.comments {
                for cg in &split_comment_groups(raw) {
                    let mut local = Vec::new();
                    check_comment_formatting(cg, &mut local);
                    for (pos, msg, edit) in local {
                        if let Some(mapped) = code::remap_reparsed_pos(
                            pass.fset(),
                            file.pos(),
                            &re_fset,
                            Pos(pos as i64),
                        )
                        .map(|p| p.0 as u32)
                        {
                            let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                            pending.push((mapped, msg, edit));
                        }
                    }
                }
            }
        }

        if need_depr {
            let docs = declaration_docs(&parsed);
            for doc in docs {
                let mut local = Vec::new();
                check_deprecated_comment(doc, &mut local);
                for (pos, msg, edit) in local {
                    if let Some(mapped) = code::remap_reparsed_pos(pass.fset(), file.pos(), &re_fset, Pos(pos as i64))
                        .map(|p| p.0 as u32) {
                        let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                        pending.push((mapped, msg, edit));
                    }
                }
            }
        }

        if need_commented_code {
            let mut local = Vec::new();
            check_commented_out_code(&parsed, params.commented_out_code_min_length, &mut local);
            for (pos, msg, edit) in local {
                if let Some(mapped) = code::remap_reparsed_pos(pass.fset(), file.pos(), &re_fset, Pos(pos as i64))
                        .map(|p| p.0 as u32) {
                    let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                    pending.push((mapped, msg, edit));
                }
            }
        }

        if need_commented_import {
            let mut local = Vec::new();
            check_commented_out_import(&parsed, &mut local);
            for (pos, msg, edit) in local {
                if let Some(mapped) = code::remap_reparsed_pos(pass.fset(), file.pos(), &re_fset, Pos(pos as i64))
                        .map(|p| p.0 as u32) {
                    let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                    pending.push((mapped, msg, edit));
                }
            }
        }

        if need_todo {
            for raw in &parsed.comments {
                for cg in &split_comment_groups(raw) {
                    let mut local = Vec::new();
                    check_todo_comment_without_detail(cg, &mut local);
                    for (pos, msg, edit) in local {
                        if let Some(mapped) = code::remap_reparsed_pos(
                            pass.fset(),
                            file.pos(),
                            &re_fset,
                            Pos(pos as i64),
                        )
                        .map(|p| p.0 as u32)
                        {
                            let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                            pending.push((mapped, msg, edit));
                        }
                    }
                }
            }
        }

        if need_doc_stub {
            let mut local = Vec::new();
            check_doc_stub(&parsed, &mut local);
            for (pos, msg, edit) in local {
                if let Some(mapped) = code::remap_reparsed_pos(pass.fset(), file.pos(), &re_fset, Pos(pos as i64))
                        .map(|p| p.0 as u32) {
                    let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                    pending.push((mapped, msg, edit));
                }
            }
        }

        if need_why_nolint {
            for raw in &parsed.comments {
                for cg in &split_comment_groups(raw) {
                    let mut local = Vec::new();
                    check_why_no_lint(cg, &mut local);
                    for (pos, msg, edit) in local {
                        if let Some(mapped) = code::remap_reparsed_pos(
                            pass.fset(),
                            file.pos(),
                            &re_fset,
                            Pos(pos as i64),
                        )
                        .map(|p| p.0 as u32)
                        {
                            let edit = remap_edit(pass, file.pos(), &re_fset, edit);
                            pending.push((mapped, msg, edit));
                        }
                    }
                }
            }
        }
    }
}

fn check_commented_out_import(file: &File, pending: &mut Pending) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(?m)^(?://|/\*)?\s*"([a-zA-Z0-9_/]+)"\s*(?:\*/)?$"#).unwrap()
    });
    for decl in &file.decls {
        let Decl::GenDecl(g) = decl else {
            break;
        };
        if g.tok != Some(Token::IMPORT) {
            break;
        }
        if !g.lparen.is_valid() {
            continue;
        }
        for cg in &file.comments {
            if cg.pos().0 > g.rparen.0 {
                break;
            }
            if cg.pos().0 < g.lparen.0 {
                continue;
            }
            for comment in &cg.list {
                for caps in re.captures_iter(&comment.text) {
                    let path = &caps[1];
                    report(
                        pending,
                        comment.slash.0 as u32,
                        "commentedOutImport",
                        format!("remove commented-out \"{path}\" import"),
                    );
                }
            }
        }
    }
}

fn function_for_local_comment<'a>(file: &'a File, cg: &CommentGroup) -> Option<&'a FuncDecl> {
    file.decls.iter().find_map(|decl| {
        let Decl::FuncDecl(f) = decl else {
            return None;
        };
        let body = f.body.as_ref()?;
        if body.lbrace.0 < cg.pos().0 && cg.end().0 < body.rbrace.0 {
            Some(f)
        } else {
            None
        }
    })
}

fn is_commented_out_code_permitted_expr(expr: &Expr) -> bool {
    match expr {
        Expr::CallExpr(_) => false,
        Expr::UnaryExpr(u) => u.op != Token::ARROW,
        _ => true,
    }
}

fn is_commented_out_code_permitted_stmt(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::ExprStmt(s) => is_commented_out_code_permitted_expr(&s.x),
        Stmt::LabeledStmt(s) => is_commented_out_code_permitted_stmt(&s.stmt),
        Stmt::DeclStmt(s) => match &s.decl {
            Decl::GenDecl(g) => g.tok == Some(Token::TYPE),
            _ => false,
        },
        Stmt::EmptyStmt(_) => true,
        _ => false,
    }
}

fn parsed_commented_out_code_stmts(text: &str) -> Option<Vec<Stmt>> {
    let src = format!("package p\nfunc _() {{\n{text}\n}}\n");
    let fset = FileSet::new();
    let parsed = parse_file(
        &fset,
        "commented_out_code.go",
        src.as_bytes(),
        // Only the statement kinds are read (see the two `permitted`
        // predicates above); the ids would go unused.
        SKIP_STAMP_NODE_IDS,
    )
    .ok()?;
    let decl = parsed.decls.into_iter().find_map(|decl| match decl {
        Decl::FuncDecl(f) => Some(f),
        _ => None,
    })?;
    decl.body
        .map(|body| body.list)
        .filter(|stmts| !stmts.is_empty())
}

fn check_commented_out_code(file: &File, min_length: usize, pending: &mut Pending) {
    static NOT_QUITE_FUNC_CALL_RE: OnceLock<Regex> = OnceLock::new();
    let not_quite_func_call = NOT_QUITE_FUNC_CALL_RE
        .get_or_init(|| Regex::new(r"\w+\s+\([^)]*\)\s*$").expect("commentedOutCode call RE"));

    for cg in &file.comments {
        let Some(func) = function_for_local_comment(file, cg) else {
            continue;
        };
        let text = cg.text();
        if text.contains("TODO")
            || text.contains("http://")
            || text.contains("https://")
            || text.contains("e.g. ")
            || (func.name.name.starts_with("Example") && text.contains("Output:"))
        {
            continue;
        }
        if text.chars().count() < min_length
            && !text.contains("print")
            && !text.contains("fmt.")
            && !text.contains("log.")
        {
            continue;
        }
        if not_quite_func_call.is_match(&text) {
            continue;
        }
        let Some(stmts) = parsed_commented_out_code_stmts(&text) else {
            continue;
        };
        // Upstream asks two different questions, and the permitted-statement
        // filter answers only the first.
        //
        //     stmt := strparse.Stmt(s)          // BadStmt unless *exactly one*
        //     if c.isPermittedStmt(stmt) { return }
        //     if stmt != strparse.BadStmt { c.warn(cg); return }
        //     ...
        //     stmt = strparse.Stmt(fmt.Sprintf("{ %s }", s))
        //     if stmt, ok := stmt.(*ast.BlockStmt); ok && len(stmt.List) != 0 {
        //         c.warn(cg)                    // no filter here
        //     }
        //
        // `strparse.Stmt` wraps the text in a function body and returns
        // `BadStmt` when the body does not hold exactly one statement, so a
        // two-statement comment never reaches `isPermittedStmt` at all — it
        // falls through to the block fallback, which warns on anything that
        // parses. guff ran the filter over *every* statement and skipped when
        // they were all permitted, so a comment holding two permitted
        // statements was silently dropped.
        //
        // ingress-nginx's `magefiles/steps/release.go:270` is the pair
        // `// dependency_updates` / `// all_updates`: two bare identifiers,
        // each permitted on its own, warned about together. The sharpest case
        // is two `type` declarations — `isPermittedStmt` returns true for a
        // lone `type aaaa int`, and upstream still warns for two of them.
        if stmts.len() == 1 && is_commented_out_code_permitted_stmt(&stmts[0]) {
            continue;
        }
        report(
            pending,
            cg.pos().0 as u32,
            "commentedOutCode",
            "may want to remove commented-out code",
        );
    }
}

/// ruleguard's `Type.Is(`string`)`: `xtypes.Identical(typ, types.Typ[String])`
/// on the recorded type. xtypes unaliases (`type S = string` matches) and
/// compares a `*types.Basic` by kind, so an untyped string constant where it
/// stays untyped (`len("abc")`, `"abc"[:]`) is not `string`, while
/// `fmt.Sprint("abc")`'s argument — converted to `any`, recorded with its
/// default type — is. A named string type does not match.
fn is_string_typed(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    matches!(artifacts.types.get(typ), TypeData::Basic(b) if b.kind() == BasicKind::String)
}

fn len_arg(expr: &Expr) -> Option<&Expr> {
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    let Expr::Ident(id) = call.fun.as_ref() else {
        return None;
    };
    if id.name != "len" || call.args.len() != 1 {
        return None;
    }
    Some(&call.args[0])
}

fn check_empty_string_test(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    let Some(arg) = len_arg(&bin.x) else {
        return;
    };
    if !is_string_typed(pass, arg) {
        return;
    }
    // `$$` and `$s` are the source as written, cut to `<...>`; the `0` is
    // compared by value.
    if !gogrep_int_lit(&bin.y, 0) {
        return;
    }
    let Some(arg_t) = rule_msg(pass, arg) else {
        return;
    };
    let Some(whole) = rule_msg(pass, &Expr::BinaryExpr(bin.clone())) else {
        return;
    };
    let suggest = match bin.op {
        Token::NEQ | Token::GTR => format!("{arg_t} != \"\""),
        Token::EQL | Token::LEQ => format!("{arg_t} == \"\""),
        _ => return,
    };
    report(
        pending,
        bin.x.pos().0 as u32,
        "emptyStringTest",
        format!("replace `{whole}` with `{suggest}`"),
    );
}

fn check_empty_fallthrough(stmt: &SwitchStmt, pending: &mut Pending) {
    let mut prev_case_default = false;
    for s in stmt.body.list.iter().rev() {
        let Stmt::CaseClause(cc) = s else {
            continue;
        };
        let mut warn = false;
        if cc.body.len() == 1 {
            if let Stmt::BranchStmt(bs) = &cc.body[0] {
                if bs.tok == Token::FALLTHROUGH {
                    warn = true;
                    if prev_case_default {
                        report(
                            pending,
                            bs.tok_pos.0 as u32,
                            "emptyFallthrough",
                            "remove empty case containing only fallthrough to default case",
                        );
                    } else if !cc.list.is_empty() {
                        report(
                            pending,
                            bs.tok_pos.0 as u32,
                            "emptyFallthrough",
                            "replace empty case containing only fallthrough with expression list",
                        );
                    }
                }
            }
        }
        if !warn {
            prev_case_default = cc.list.is_empty();
        }
    }
}

fn check_empty_decl(g: &guff::ast::GenDecl, pending: &mut Pending) {
    if !g.lparen.is_valid() || !g.specs.is_empty() {
        return;
    }
    let msg = match g.tok {
        Some(Token::VAR) => "empty var() block",
        Some(Token::CONST) => "empty const() block",
        Some(Token::TYPE) => "empty type() block",
        _ => return,
    };
    report(pending, g.tok_pos.0 as u32, "emptyDecl", msg);
}

fn check_octal_literal(lit: &BasicLit, pending: &mut Pending) {
    if lit.kind != Some(Token::INT) {
        return;
    }
    let v = lit.value.as_str();
    if !v.starts_with('0') || v.len() == 1 {
        return;
    }
    let second = v.as_bytes()[1];
    // Old-style octal: 0[0-7]... — skip 0x/0X/0b/0B/0o/0O.
    if !second.is_ascii_digit() {
        return;
    }
    report(
        pending,
        lit.pos().0 as u32,
        "octalLiteral",
        format!("use new octal literal style, 0o{}", &v[1..]),
    );
}

fn check_nil_val_return(pass: &Pass<'_>, stmt: &IfStmt, pending: &mut Pending) {
    if stmt.body.list.len() != 1 {
        return;
    }
    let Stmt::ReturnStmt(ret) = &stmt.body.list[0] else {
        return;
    };
    let Expr::BinaryExpr(expr) = &stmt.cond else {
        return;
    };
    if expr.op != Token::EQL {
        return;
    }
    // A call has to run twice, so what it returned the first time says nothing.
    if !side_effect_free(pass, &expr.x)
        || !matches!(&*expr.y, Expr::Ident(id) if id.name == "nil")
    {
        return;
    }
    for res in &ret.results {
        if exprs_equal(&expr.x, res) {
            let Some(val) = node_text(pass, &expr.x) else {
                continue;
            };
            report(
                pending,
                ret.return_.0 as u32,
                "nilValReturn",
                format!("returned expr is always nil; replace {val} with nil"),
            );
            break;
        }
    }
}

fn check_yoda_style(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    if bin.op != Token::EQL && bin.op != Token::NEQ {
        return;
    }
    let lhs_const = matches!(&*bin.x, Expr::BasicLit(_))
        || matches!(&*bin.x, Expr::Ident(id) if id.name == "nil");
    let rhs_lit = matches!(&*bin.y, Expr::BasicLit(_));
    if !lhs_const || rhs_lit {
        return;
    }
    // `$x` and `$constval` are the source as written, cut to `<...>`.
    let Some(x_t) = rule_msg(pass, &bin.x) else {
        return;
    };
    let Some(y_t) = rule_msg(pass, &bin.y) else {
        return;
    };
    let op = if bin.op == Token::EQL { "==" } else { "!=" };
    report(
        pending,
        bin.x.pos().0 as u32,
        "yodaStyleExpr",
        format!("consider to change order in expression to {y_t} {op} {x_t}"),
    );
}

/// ruleguard's `isConstant`: the recorded `TypeAndValue` carries a value.
fn is_const_value(pass: &Pass<'_>, expr: &Expr) -> bool {
    pass.types_info()
        .and_then(|info| info.types.get(&expr.id()))
        .is_some_and(|tav| tav.val.is_some())
}

/// ruleguard's `isConstantSlice` (`ruleguard/utils.go`): `[]byte("lit")` — a
/// one-argument call whose argument is a string `BasicLit` and whose callee's
/// type is a slice of a basic `uint8` — or a composite literal whose elements
/// are all constants.
fn is_constant_slice(pass: &Pass<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::CallExpr(call) => {
            if call.args.len() != 1 {
                return false;
            }
            if !matches!(&call.args[0], Expr::BasicLit(l) if l.kind == Some(Token::STRING)) {
                return false;
            }
            let (Some(typ), Some(artifacts)) = (type_of(pass, &call.fun), pass.pkg().type_artifacts.as_ref())
            else {
                return false;
            };
            let TypeData::Slice(sl) = artifacts.types.get(typ) else {
                return false;
            };
            matches!(artifacts.types.get(sl.elem()), TypeData::Basic(b) if b.kind() == BasicKind::Uint8)
        }
        Expr::CompositeLit(lit) => lit.elts.iter().all(|e| is_const_value(pass, e)),
        _ => false,
    }
}

fn is_const_expr(pass: &Pass<'_>, expr: &Expr) -> bool {
    if let Some(info) = pass.types_info() {
        if let Some(tav) = info.types.get(&expr.id()) {
            if tav.val.is_some() {
                return true;
            }
        }
    }
    match expr {
        Expr::BasicLit(_) => true,
        Expr::ParenExpr(p) => is_const_expr(pass, &p.x),
        Expr::UnaryExpr(u)
            if matches!(
                u.op,
                Token::ADD | Token::SUB | Token::XOR | Token::NOT | Token::AND
            ) =>
        {
            is_const_expr(pass, &u.x)
        }
        Expr::BinaryExpr(b) => is_const_expr(pass, &b.x) && is_const_expr(pass, &b.y),
        _ => false,
    }
}

fn is_pkg_name(pass: &Pass<'_>, id: &Ident) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(&obj) = info.uses.get(&id.id) else {
        return false;
    };
    matches!(artifacts.objects.get(obj), ObjectData::PkgName(_))
}

fn check_defer_unlambda(pass: &Pass<'_>, d: &DeferStmt, pending: &mut Pending) {
    let call = &d.call;
    if !call.args.is_empty() {
        return;
    }
    let Expr::FuncLit(fl) = call.fun.as_ref() else {
        return;
    };
    if fl.body.list.len() != 1 {
        return;
    }
    let Stmt::ExprStmt(es) = &fl.body.list[0] else {
        return;
    };
    let Expr::CallExpr(inner) = &es.x else {
        return;
    };
    if !inner.args.iter().all(|a| is_const_expr(pass, a)) {
        return;
    }
    // `$args` is a `$*args` capture: the source from the first argument to the
    // last, as written, cut to `<...>` like every message capture.
    let args = ruleguard_truncate(&fprint_args(pass, &inner.args));
    let rewrite = match inner.fun.as_ref() {
        Expr::Ident(id) if id.name == "panic" || id.name == "recover" => return,
        Expr::Ident(id) => {
            if args.is_empty() {
                format!("defer {}()", id.name)
            } else {
                format!("defer {}({args})", id.name)
            }
        }
        Expr::SelectorExpr(sel) => {
            let Expr::Ident(pkg) = sel.x.as_ref() else {
                return;
            };
            if !is_pkg_name(pass, pkg) {
                return;
            }
            if args.is_empty() {
                format!("defer {}.{}()", pkg.name, sel.sel.name)
            } else {
                format!("defer {}.{}({args})", pkg.name, sel.sel.name)
            }
        }
        _ => return,
    };
    report(
        pending,
        d.defer_.0 as u32,
        "deferUnlambda",
        format!("can rewrite as `{rewrite}`"),
    );
}

fn check_init_clause(
    nodes: &CommentedNodes<'_, '_>,
    name: &str,
    init: Option<&Stmt>,
    pos: u32,
    pending: &mut Pending,
) {
    let Some(init) = init else {
        return;
    };
    if matches!(init, Stmt::AssignStmt(_)) {
        return;
    }
    let Some(clause) = nodes.stmt_text(init) else {
        return;
    };
    report(
        pending,
        pos,
        "initClause",
        format!("consider to move `{clause}` before {name}"),
    );
}

fn is_builtin_name(name: &str) -> bool {
    matches!(
        name,
        "any"
            | "bool"
            | "byte"
            | "comparable"
            | "complex64"
            | "complex128"
            | "error"
            | "float32"
            | "float64"
            | "int"
            | "int8"
            | "int16"
            | "int32"
            | "int64"
            | "rune"
            | "string"
            | "uint"
            | "uint8"
            | "uint16"
            | "uint32"
            | "uint64"
            | "uintptr"
            | "true"
            | "false"
            | "iota"
            | "nil"
            | "append"
            | "cap"
            | "clear"
            | "close"
            | "complex"
            | "copy"
            | "delete"
            | "imag"
            | "len"
            | "make"
            | "min"
            | "max"
            | "new"
            | "panic"
            | "print"
            | "println"
            | "real"
            | "recover"
    )
}

fn warn_builtin_shadow(ident: &Ident, checker: &str, pending: &mut Pending) {
    if is_builtin_name(&ident.name) {
        report(
            pending,
            ident.pos().0 as u32,
            checker,
            format!("shadowing of predeclared identifier: {}", ident.name),
        );
    }
}

fn check_builtin_shadow_fields(fields: Option<&FieldList>, pending: &mut Pending) {
    let Some(fl) = fields else {
        return;
    };
    for field in &fl.list {
        for name in &field.names {
            warn_builtin_shadow(name, "builtinShadow", pending);
        }
    }
}

fn is_def_ident(pass: &Pass<'_>, id: &Ident) -> bool {
    let Some(info) = pass.types_info() else {
        // Without types info, treat DEFINE LHS idents as defs (best-effort).
        return true;
    };
    info.defs.get(&id.id).copied().flatten().is_some()
}

fn check_builtin_shadow_assign(pass: &Pass<'_>, a: &AssignStmt, pending: &mut Pending) {
    if a.tok != Some(Token::DEFINE) {
        return;
    }
    for lhs in &a.lhs {
        let Expr::Ident(id) = lhs else {
            continue;
        };
        if is_def_ident(pass, id) {
            warn_builtin_shadow(id, "builtinShadow", pending);
        }
    }
}

fn check_builtin_shadow_value_spec(spec: &ValueSpec, pending: &mut Pending) {
    for name in &spec.names {
        warn_builtin_shadow(name, "builtinShadow", pending);
    }
}

/// `astwalk.localDefWalker`: the signature (receiver last), then the body.
/// Both an assignment (`:=` or not) and a declaration end the descent, so a
/// function literal on the right of either is not looked into.
fn check_builtin_shadow_func(pass: &Pass<'_>, f: &FuncDecl, pending: &mut Pending) {
    let Some(body) = &f.body else {
        return;
    };
    check_builtin_shadow_fields(f.ty.params.as_ref(), pending);
    check_builtin_shadow_fields(f.ty.results.as_ref(), pending);
    check_builtin_shadow_fields(f.recv.as_ref(), pending);
    walk::preorder_prune(NodeRef::BlockStmt(body), |n| match n {
        NodeRef::AssignStmt(a) => {
            check_builtin_shadow_assign(pass, a, pending);
            false
        }
        NodeRef::GenDecl(g) => {
            for spec in &g.specs {
                if let Spec::ValueSpec(vs) = spec {
                    check_builtin_shadow_value_spec(vs, pending);
                }
            }
            false
        }
        _ => true,
    });
}

fn check_builtin_shadow_decl(decl: &Decl, pending: &mut Pending) {
    match decl {
        Decl::FuncDecl(f) if f.recv.is_none() => {
            warn_builtin_shadow(&f.name, "builtinShadowDecl", pending);
        }
        Decl::GenDecl(g) => {
            for spec in &g.specs {
                match spec {
                    Spec::ValueSpec(vs) => {
                        for name in &vs.names {
                            warn_builtin_shadow(name, "builtinShadowDecl", pending);
                        }
                    }
                    Spec::TypeSpec(ts) => {
                        warn_builtin_shadow(&ts.name, "builtinShadowDecl", pending)
                    }
                    Spec::ImportSpec(_) => {}
                }
            }
        }
        _ => {}
    }
}

fn check_dup_import(pass: &Pass<'_>, file: &File, pending: &mut Pending) {
    let mut by_path: BTreeMap<String, Vec<&guff::ast::ImportSpec>> = BTreeMap::new();
    for imp in &file.imports {
        by_path.entry(imp.path.value.clone()).or_default().push(imp);
    }
    // The findings are sorted by line at the end, which leaves those of one line
    // as they come: by path here, where upstream ranges over a map.
    for import_list in by_path.values() {
        if import_list.len() < 2 {
            continue;
        }
        let mut lines: Vec<i64> = import_list
            .iter()
            .map(|imp| pass.fset().position(imp.path.value_pos).line)
            .collect();
        lines.sort_unstable();
        let mut msg = format!(
            "package is imported {} times under different aliases on lines",
            import_list.len()
        );
        for (idx, line) in lines.iter().enumerate() {
            if idx == lines.len() - 1 && lines.len() > 1 {
                msg.push_str(" and");
            } else if idx > 0 {
                msg.push(',');
            }
            msg.push_str(&format!(" {line}"));
        }
        for imp in import_list {
            // `ast.ImportSpec.Pos()` is the alias when there is one, so an
            // aliased duplicate reports on the alias, not on the path literal.
            let pos = imp
                .name
                .as_ref()
                .map_or(imp.path.value_pos, |name| name.pos());
            report(
                pending,
                pos.0 as u32,
                "dupImport",
                msg.clone(),
            );
        }
    }
}

fn check_filepath_join(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if !(name == "filepath.Join"
        || name == "path/filepath.Join"
        || name.ends_with("/filepath.Join"))
    {
        return;
    }
    for arg in &call.args {
        let Expr::BasicLit(lit) = arg else {
            continue;
        };
        if lit.value.contains('/') || lit.value.contains('\\') {
            let Some(text) = expr_text(arg) else {
                continue;
            };
            report(
                pending,
                lit.value_pos.0 as u32,
                "filepathJoin",
                format!("{text} contains a path separator"),
            );
        }
    }
}

/// `optimizeParams` (`paramTypeCombine_checker.go`): merge each run of
/// adjacent fields whose types are `astequal`. `None` is upstream returning
/// `params` itself (unnamed, fewer than two fields, or `(` and `)` on
/// different lines); a merged list is a fresh `FieldList` with no `(`/`)`
/// positions, which is what the printer then lays out on one line.
///
/// guff used to compare the types as `expr_text` strings, which has no case for
/// `[]T`, `map`, `chan`, `func`, `interface` or `struct` types — any field typed
/// that way made the whole function quiet (weaviate: 196 `[]byte` pairs).
fn optimize_params(pass: &Pass<'_>, params: Option<&FieldList>) -> Option<FieldList> {
    let params = params?;
    if params.list.len() < 2 || params.list[0].names.is_empty() || params_are_multi_line(pass, params)
    {
        return None;
    }
    let mut list: Vec<Field> = Vec::with_capacity(params.list.len());
    for (i, p) in params.list.iter().enumerate() {
        let same = i > 0
            && match (&p.ty, &params.list[i - 1].ty) {
                (Some(x), Some(y)) => exprs_equal(x, y),
                (None, None) => true,
                _ => false,
            };
        if same {
            if let Some(last) = list.last_mut() {
                last.names.extend(p.names.iter().cloned());
            }
        } else {
            list.push(Field {
                doc: None,
                names: p.names.clone(),
                ty: p.ty.clone(),
                tag: None,
                comment: None,
                id: 0,
            });
        }
    }
    if list.len() == params.list.len() {
        // Same fields, same names, same types: `astequal.Expr` would call the
        // two function types equal and upstream would not warn.
        return None;
    }
    Some(FieldList {
        opening: Pos::default(),
        list,
        closing: Pos::default(),
    })
}

fn params_are_multi_line(pass: &Pass<'_>, params: &FieldList) -> bool {
    if !params.opening.is_valid() || !params.closing.is_valid() {
        return false;
    }
    let start = pass.fset().position(params.opening).line;
    let end = pass.fset().position(params.closing).line;
    start != end
}

/// `paramTypeCombine`: both function types are interpolated with `astfmt`,
/// i.e. `go/printer` over the real `FileSet`. The printer strips parentheses
/// around parameter types (`stripParensAlways`), keeps the line breaks of a
/// multi-line parameter list it did not touch, and drops comments, so the
/// message is rendered by the printer port rather than assembled by hand.
fn check_param_type_combine(pass: &Pass<'_>, f: &FuncDecl, pending: &mut Pending) {
    let opt_params = optimize_params(pass, f.ty.params.as_ref());
    let opt_results = optimize_params(pass, f.ty.results.as_ref());
    if opt_params.is_none() && opt_results.is_none() {
        return;
    }
    let mut optimized = f.ty.clone();
    if let Some(p) = opt_params {
        optimized.params = Some(p);
    }
    if let Some(r) = opt_results {
        optimized.results = Some(r);
    }
    let before = Expr::FuncType(Box::new(f.ty.clone()));
    let after = Expr::FuncType(Box::new(optimized));
    let (Some(before), Some(after)) = (node_text(pass, &before), node_text(pass, &after)) else {
        return;
    };
    report(
        pending,
        f.ty.pos().0 as u32,
        "paramTypeCombine",
        format!("{before} could be replaced with {after}"),
    );
}

/// `[]T{…}`, or the conversion `[]T(nil)` spelled exactly so: a named slice
/// type, parentheses or any other operand is not a literal upstream.
fn is_slice_literal(pass: &Pass<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::CompositeLit(_) => true,
        Expr::CallExpr(c) => {
            matches!(c.fun.as_ref(), Expr::ArrayType(_))
                && matches!(c.args.as_slice(), [arg @ Expr::Ident(_)] if code::is_nil(pass, arg))
        }
        _ => false,
    }
}

fn check_range_append_all(pass: &Pass<'_>, rs: &RangeStmt, pending: &mut Pending) {
    if rs.body.list.is_empty() {
        return;
    }
    let Expr::Ident(range_id) = &rs.x else {
        return;
    };
    let Some(range_obj) = code::object_of(pass, range_id) else {
        return;
    };
    walk::inspect(NodeRef::BlockStmt(&rs.body), |n| {
        let Some(n) = n else {
            return true;
        };
        let NodeRef::CallExpr(call) = n else {
            return true;
        };
        if call.args.len() != 2 || !call.ellipsis.is_valid() {
            return true;
        }
        let is_append = match call.fun.as_ref() {
            Expr::Ident(id) => id.name == "append",
            _ => false,
        };
        if !is_append || is_slice_literal(pass, &call.args[0]) {
            return true;
        }
        let Expr::Ident(from) = &call.args[1] else {
            return true;
        };
        if code::object_of(pass, from) == Some(range_obj) {
            report(
                pending,
                from.pos().0 as u32,
                "rangeAppendAll",
                format!("append all `{}` data while range it", from.name),
            );
        }
        true
    });
}

fn is_slice_typed(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    matches!(artifacts.types.get(typ), TypeData::Slice(_))
}

fn contains_index_of(tree: &Expr, x: &Expr) -> bool {
    match tree {
        Expr::IndexExpr(ix) => exprs_equal(x, &ix.x) || contains_index_of(&ix.index, x),
        Expr::ParenExpr(p) => contains_index_of(&p.x, x),
        Expr::UnaryExpr(u) => contains_index_of(&u.x, x),
        Expr::BinaryExpr(b) => contains_index_of(&b.x, x) || contains_index_of(&b.y, x),
        Expr::CallExpr(c) => {
            contains_index_of(&c.fun, x) || c.args.iter().any(|a| contains_index_of(a, x))
        }
        Expr::SelectorExpr(s) => contains_index_of(&s.x, x),
        Expr::SliceExpr(s) => {
            contains_index_of(&s.x, x)
                || s.low.as_ref().is_some_and(|e| contains_index_of(e, x))
                || s.high.as_ref().is_some_and(|e| contains_index_of(e, x))
                || s.max.as_ref().is_some_and(|e| contains_index_of(e, x))
        }
        Expr::StarExpr(s) => contains_index_of(&s.x, x),
        Expr::TypeAssertExpr(a) => contains_index_of(&a.x, x),
        Expr::IndexListExpr(ix) => {
            contains_index_of(&ix.x, x) || ix.indices.iter().any(|i| contains_index_of(i, x))
        }
        Expr::KeyValueExpr(kv) => contains_index_of(&kv.key, x) || contains_index_of(&kv.value, x),
        Expr::CompositeLit(lit) => lit.elts.iter().any(|e| contains_index_of(e, x)),
        _ => false,
    }
}

fn check_weak_cond(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    let lhs = unparen(&bin.x);
    let rhs = unparen(&bin.y);
    let Expr::BinaryExpr(lhs_bin) = lhs else {
        return;
    };
    if !code::is_nil(pass, &lhs_bin.y) {
        return;
    }
    if !is_slice_typed(pass, &lhs_bin.x) {
        return;
    }
    let pat1 = bin.op == Token::LAND && lhs_bin.op == Token::NEQ;
    let pat2 = bin.op == Token::LOR && lhs_bin.op == Token::EQL;
    if !pat1 && !pat2 {
        return;
    }
    if !contains_index_of(rhs, &lhs_bin.x) {
        return;
    }
    let Some(whole) = binary_text(pass, bin) else {
        return;
    };
    report(
        pending,
        bin.x.pos().0 as u32,
        "weakCond",
        format!("suspicious `{whole}`; nil check may not be enough, check for len"),
    );
}

fn signature_of(pass: &Pass<'_>, typ: TypeId) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = unalias_readonly(&artifacts.types, typ);
    match artifacts.types.get(typ) {
        TypeData::Signature(_) => Some(typ),
        _ => None,
    }
}

/// upstream `isOptionType`, which starts with `typeInfo.Underlying()`.
///
/// [`signature_of`] unaliases but stops at a `Named`, so a variadic parameter
/// declared over a *named* func type — `func And(filters ...Func) Func`, which
/// is how cluster-api's `util/collections` spells it — never looked like an
/// option type and `dupOption` stayed silent. An unnamed `...func(int) bool`
/// element worked, which is what made the shape look unreachable at first.
fn is_option_func_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts0) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts0.types, typ).underlying(&artifacts0.types);
    let Some(sig) = signature_of(pass, typ) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let TypeData::Signature(s) = artifacts.types.get(sig) else {
        return false;
    };
    tuple_len(&artifacts.types, s.params()) > 0
}

fn check_dup_option(pass: &Pass<'_>, call: &CallExpr, pending: &mut Pending) {
    if call.args.is_empty() || call.ellipsis != NO_POS {
        return;
    }
    let Some(fun_ty) = type_of(pass, &call.fun) else {
        return;
    };
    let Some(sig) = signature_of(pass, fun_ty) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let TypeData::Signature(s) = artifacts.types.get(sig) else {
        return;
    };
    if !s.variadic() {
        return;
    }
    let nparams = tuple_len(&artifacts.types, s.params());
    if nparams == 0 {
        return;
    }
    let last = nparams - 1;
    if last > call.args.len() {
        return;
    }
    let last_param = tuple_at(&artifacts.types, s.params().unwrap(), last);
    let Some(last_ty) = last_param.typ(&artifacts.objects) else {
        return;
    };
    let last_ty = unalias_readonly(&artifacts.types, last_ty);
    let TypeData::Slice(slice) = artifacts.types.get(last_ty) else {
        return;
    };
    if !is_option_func_type(pass, slice.elem()) {
        return;
    }
    let mut seen = HashSet::new();
    for arg in &call.args[last..] {
        let Some(code) = expr_text(arg) else {
            continue;
        };
        if !seen.insert(code.clone()) {
            let code = node_text(pass, arg).unwrap_or(code);
            report(
                pending,
                arg.pos().0 as u32,
                "dupOption",
                format!("function argument `{code}` is duplicated"),
            );
        }
    }
}

fn is_type_expr(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    info.types
        .get(&expr.id())
        .is_some_and(|tv| tv.mode == OperandMode::TypeExpr)
}

fn check_method_expr_call(pass: &Pass<'_>, call: &CallExpr, pending: &mut Pending) {
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return;
    };
    if call.args.is_empty() {
        return;
    }
    if matches!(&call.args[0], Expr::Ident(id) if id.name == "nil") {
        return;
    }
    if !is_type_expr(pass, &sel.x) {
        return;
    }
    let Some(fun_t) = node_text(pass, &call.fun) else {
        return;
    };
    let mut recv = &call.args[0];
    if let Expr::UnaryExpr(u) = recv {
        if u.op == Token::AND {
            recv = &u.x;
        }
    }
    // `&ast.SelectorExpr{X: call.Args[0], Sel: selector.Sel}`, printed.
    let suggestion = Expr::SelectorExpr(SelectorExpr {
        x: Box::new(recv.clone()),
        ..sel.clone()
    });
    let Some(suggestion) = node_text(pass, &suggestion) else {
        return;
    };
    report(
        pending,
        call.fun.pos().0 as u32,
        "methodExprCall",
        format!("consider to change `{fun_t}` to `{suggestion}`"),
    );
}

/// `rangeExprCopy.sizeThreshold`'s default, from go-critic's own `Params`.
pub(crate) const DEFAULT_RANGE_EXPR_COPY_SIZE_THRESHOLD: i64 = 512;

fn check_range_expr_copy(
    nodes: &CommentedNodes<'_, '_>,
    rs: &RangeStmt,
    size_threshold: i64,
    pending: &mut Pending,
) {
    if rs.key.is_none() || rs.value.is_none() {
        return;
    }
    let pass = nodes.pass;
    let Some(info) = pass.types_info() else {
        return;
    };
    let Some(tv) = info.types.get(&rs.x.id()) else {
        return;
    };
    if tv.mode != OperandMode::Variable {
        return;
    }
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    // `tv.Type.(*types.Array)`: neither a defined array type nor an alias.
    if !matches!(artifacts.types.get(tv.typ), TypeData::Array(_)) {
        return;
    }
    let Some(size) = critic_size_of(pass, tv.typ).filter(|&size| size >= size_threshold) else {
        return;
    };
    let Some(x_t) = nodes.expr_text(&rs.x) else {
        return;
    };
    report(
        pending,
        rs.for_.0 as u32,
        "rangeExprCopy",
        format!("copy of {x_t} ({size} bytes) can be avoided with &{x_t}"),
    );
}

fn domain_pattern_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[^\\]\.(com|org|info|net|ru|de)\b").expect("domain pattern regex")
    })
}

fn check_regexp_pattern(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    match name {
        "regexp.Compile"
        | "regexp.CompilePOSIX"
        | "regexp.MustCompile"
        | "regexp.MustCompilePOSIX"
        | "regexp.MustCompilePosix" => {}
        _ => return,
    }
    if call.args.is_empty() {
        return;
    }
    let Some(pat) = code::expr_to_string(pass, &call.args[0]).or_else(|| match &call.args[0] {
        Expr::BasicLit(b) if b.kind == Some(Token::STRING) => {
            Some(b.value.trim_matches(|c| c == '"' || c == '`').to_string())
        }
        _ => None,
    }) else {
        return;
    };
    if let Some(caps) = domain_pattern_re().captures(&pat) {
        let domain = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        report(
            pending,
            call.args[0].pos().0 as u32,
            "regexpPattern",
            format!("'.{domain}' should probably be '\\.{domain}'"),
        );
    }
}

fn check_bad_regexp(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    match name {
        "regexp.Compile" | "regexp.MustCompile" => {}
        _ => return,
    }
    if call.args.is_empty() {
        return;
    }
    let Some(pat) = code::expr_to_string(pass, &call.args[0]).or_else(|| match &call.args[0] {
        Expr::BasicLit(b) if b.kind == Some(Token::STRING) => {
            Some(b.value.trim_matches(|c| c == '"' || c == '`').to_string())
        }
        _ => None,
    }) else {
        return;
    };
    let pos = call.args[0].pos().0 as u32;
    for msg in gocritic_bad_regexp::check_pattern(&pat) {
        report(pending, pos, "badRegexp", msg);
    }
}

fn check_regexp_simplify(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    match name {
        "regexp.Compile" | "regexp.MustCompile" => {}
        _ => return,
    }
    if call.args.is_empty() {
        return;
    }
    let Some(pat) = code::expr_to_string(pass, &call.args[0]).or_else(|| match &call.args[0] {
        Expr::BasicLit(b) if b.kind == Some(Token::STRING) => {
            Some(b.value.trim_matches(|c| c == '"' || c == '`').to_string())
        }
        _ => None,
    }) else {
        return;
    };
    if let Some(simplified) = gocritic_regexp_simplify::simplify(&pat) {
        report(
            pending,
            call.args[0].pos().0 as u32,
            "regexpSimplify",
            format!("can re-write `{pat}` as `{simplified}`"),
        );
    }
}

fn side_effect_free_approx(expr: &Expr) -> bool {
    match expr {
        Expr::CallExpr(_) => false,
        Expr::UnaryExpr(u) if u.op == Token::ARROW => false,
        Expr::ParenExpr(p) => side_effect_free_approx(&p.x),
        Expr::UnaryExpr(u) => side_effect_free_approx(&u.x),
        Expr::BinaryExpr(b) => side_effect_free_approx(&b.x) && side_effect_free_approx(&b.y),
        Expr::SelectorExpr(s) => side_effect_free_approx(&s.x),
        Expr::IndexExpr(ix) => side_effect_free_approx(&ix.x) && side_effect_free_approx(&ix.index),
        Expr::SliceExpr(s) => {
            side_effect_free_approx(&s.x)
                && s.low.as_ref().is_none_or(|e| side_effect_free_approx(e))
                && s.high.as_ref().is_none_or(|e| side_effect_free_approx(e))
                && s.max.as_ref().is_none_or(|e| side_effect_free_approx(e))
        }
        Expr::StarExpr(s) => side_effect_free_approx(&s.x),
        Expr::TypeAssertExpr(a) => side_effect_free_approx(&a.x),
        Expr::IndexListExpr(ix) => {
            side_effect_free_approx(&ix.x) && ix.indices.iter().all(side_effect_free_approx)
        }
        Expr::KeyValueExpr(kv) => {
            side_effect_free_approx(&kv.key) && side_effect_free_approx(&kv.value)
        }
        Expr::CompositeLit(lit) => lit.elts.iter().all(side_effect_free_approx),
        _ => true,
    }
}

fn contains_expr(tree: &Expr, needle: &Expr) -> bool {
    if exprs_equal(tree, needle) {
        return true;
    }
    match tree {
        Expr::ParenExpr(p) => contains_expr(&p.x, needle),
        Expr::UnaryExpr(u) => contains_expr(&u.x, needle),
        Expr::BinaryExpr(b) => contains_expr(&b.x, needle) || contains_expr(&b.y, needle),
        Expr::CallExpr(c) => {
            contains_expr(&c.fun, needle) || c.args.iter().any(|a| contains_expr(a, needle))
        }
        Expr::SelectorExpr(s) => contains_expr(&s.x, needle),
        Expr::IndexExpr(ix) => contains_expr(&ix.x, needle) || contains_expr(&ix.index, needle),
        Expr::SliceExpr(s) => {
            contains_expr(&s.x, needle)
                || s.low.as_ref().is_some_and(|e| contains_expr(e, needle))
                || s.high.as_ref().is_some_and(|e| contains_expr(e, needle))
                || s.max.as_ref().is_some_and(|e| contains_expr(e, needle))
        }
        Expr::StarExpr(s) => contains_expr(&s.x, needle),
        Expr::TypeAssertExpr(a) => contains_expr(&a.x, needle),
        Expr::IndexListExpr(ix) => {
            contains_expr(&ix.x, needle) || ix.indices.iter().any(|i| contains_expr(i, needle))
        }
        Expr::KeyValueExpr(kv) => {
            contains_expr(&kv.key, needle) || contains_expr(&kv.value, needle)
        }
        Expr::CompositeLit(lit) => lit.elts.iter().any(|e| contains_expr(e, needle)),
        _ => false,
    }
}

fn contains_index_ident(tree: &Expr, index_name: &str) -> bool {
    match tree {
        Expr::IndexExpr(ix) => {
            matches!(ix.index.as_ref(), Expr::Ident(id) if id.name == index_name)
                || contains_index_ident(&ix.x, index_name)
                || contains_index_ident(&ix.index, index_name)
        }
        Expr::ParenExpr(p) => contains_index_ident(&p.x, index_name),
        Expr::UnaryExpr(u) => contains_index_ident(&u.x, index_name),
        Expr::BinaryExpr(b) => {
            contains_index_ident(&b.x, index_name) || contains_index_ident(&b.y, index_name)
        }
        Expr::CallExpr(c) => {
            contains_index_ident(&c.fun, index_name)
                || c.args.iter().any(|a| contains_index_ident(a, index_name))
        }
        Expr::SelectorExpr(s) => contains_index_ident(&s.x, index_name),
        Expr::SliceExpr(s) => {
            contains_index_ident(&s.x, index_name)
                || s.low
                    .as_ref()
                    .is_some_and(|e| contains_index_ident(e, index_name))
                || s.high
                    .as_ref()
                    .is_some_and(|e| contains_index_ident(e, index_name))
                || s.max
                    .as_ref()
                    .is_some_and(|e| contains_index_ident(e, index_name))
        }
        Expr::StarExpr(s) => contains_index_ident(&s.x, index_name),
        Expr::TypeAssertExpr(a) => contains_index_ident(&a.x, index_name),
        Expr::IndexListExpr(ix) => {
            contains_index_ident(&ix.x, index_name)
                || ix
                    .indices
                    .iter()
                    .any(|i| contains_index_ident(i, index_name))
        }
        Expr::KeyValueExpr(kv) => {
            contains_index_ident(&kv.key, index_name) || contains_index_ident(&kv.value, index_name)
        }
        Expr::CompositeLit(lit) => lit.elts.iter().any(|e| contains_index_ident(e, index_name)),
        _ => false,
    }
}

fn unwrap_slice_arg(expr: &Expr) -> &Expr {
    match unparen(expr) {
        Expr::SliceExpr(s) => unwrap_slice_arg(&s.x),
        other => other,
    }
}

fn sort_less_params(ty: &FuncType) -> Option<(&Ident, &Ident)> {
    let params = ty.params.as_ref()?;
    let mut idents = Vec::new();
    for field in &params.list {
        for name in &field.names {
            idents.push(name);
        }
    }
    if idents.len() == 2 {
        Some((idents[0], idents[1]))
    } else {
        None
    }
}

fn check_sort_slice(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    if call.args.len() != 2 {
        return;
    }
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "sort.Slice" && name != "sort.SliceStable" {
        return;
    }
    let slice = unwrap_slice_arg(&call.args[0]);
    if !side_effect_free_approx(slice) {
        return;
    }
    let Expr::FuncLit(less) = &call.args[1] else {
        return;
    };
    let Some((ivar, jvar)) = sort_less_params(&less.ty) else {
        return;
    };
    if less.body.list.len() != 1 {
        return;
    }
    let Stmt::ReturnStmt(ret) = &less.body.list[0] else {
        return;
    };
    if ret.results.len() != 1 {
        return;
    }
    let cmp = unparen(&ret.results[0]);
    let Expr::BinaryExpr(bin) = cmp else {
        return;
    };
    if !matches!(bin.op, Token::LSS | Token::LEQ | Token::GTR | Token::GEQ) {
        return;
    }
    if !side_effect_free_approx(cmp) {
        return;
    }
    if !contains_expr(&bin.x, slice) && !contains_expr(&bin.y, slice) {
        let Some(slice_t) = node_text(pass, slice) else {
            return;
        };
        report(
            pending,
            bin.x.pos().0 as u32,
            "sortSlice",
            format!("cmp func must use {slice_t} slice in comparison"),
        );
    }
    if contains_index_ident(&bin.x, &jvar.name) && contains_index_ident(&bin.y, &ivar.name) {
        report(
            pending,
            bin.x.pos().0 as u32,
            "sortSlice",
            format!(
                "unusual order of {{{},{}}} params in comparison",
                ivar.name, jvar.name
            ),
        );
    }
}

fn type_is_rows_like(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    match artifacts.types.get(typ) {
        TypeData::Pointer(p) => type_is_rows_like(pass, p.elem()),
        TypeData::Named(_) => named_obj(&artifacts.types, typ).name(&artifacts.objects) == "Rows",
        _ => false,
    }
}

fn func_is_exec(pass: &Pass<'_>, func_oid: guff_types::arena::ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Func(f) = artifacts.objects.get(func_oid) else {
        return false;
    };
    if f.name() != "Exec" {
        return false;
    }
    let Some(sig) = f.typ() else {
        return false;
    };
    let TypeData::Signature(s) = artifacts.types.get(sig) else {
        return false;
    };
    if tuple_len(&artifacts.types, s.results()) != 2 {
        return false;
    }
    let nparams = tuple_len(&artifacts.types, s.params());
    if nparams == 0 {
        return false;
    }
    let first = tuple_at(&artifacts.types, s.params().unwrap(), 0);
    let Some(first_ty) = first.typ(&artifacts.objects) else {
        return false;
    };
    let first_ty = unalias_readonly(&artifacts.types, first_ty);
    matches!(
        artifacts.types.get(first_ty),
        TypeData::Basic(b) if b.kind() == BasicKind::String
    )
}

fn type_has_exec_method(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    match artifacts.types.get(typ) {
        TypeData::Pointer(p) => type_has_exec_method(pass, p.elem()),
        TypeData::Named(n) => {
            for i in 0..n.num_methods() {
                if func_is_exec(pass, n.method(i)) {
                    return true;
                }
            }
            if let Some(under) = n.underlying() {
                let under = unalias_readonly(&artifacts.types, under);
                match artifacts.types.get(under) {
                    TypeData::Interface(iface) => {
                        for i in 0..iface.num_explicit_methods() {
                            if func_is_exec(pass, iface.explicit_method(i)) {
                                return true;
                            }
                        }
                    }
                    TypeData::Struct(st) => {
                        for i in 0..st.num_fields() {
                            let oid = st.field(i);
                            let ObjectData::Var(v) = artifacts.objects.get(oid) else {
                                continue;
                            };
                            if v.embedded() && type_has_exec_method(pass, v.typ()) {
                                return true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            false
        }
        TypeData::Interface(iface) => {
            for i in 0..iface.num_explicit_methods() {
                if func_is_exec(pass, iface.explicit_method(i)) {
                    return true;
                }
            }
            false
        }
        TypeData::Struct(st) => {
            for i in 0..st.num_fields() {
                let oid = st.field(i);
                let ObjectData::Var(v) = artifacts.objects.get(oid) else {
                    continue;
                };
                if v.embedded() && type_has_exec_method(pass, v.typ()) {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn query_call_is_rows_query(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return false;
    };
    match sel.sel.name.as_str() {
        "Query" | "QueryContext" | "Queryx" | "QueryxContext" => {}
        _ => return false,
    }
    let Some(fun_ty) = type_of(pass, &call.fun) else {
        return false;
    };
    let Some(sig) = signature_of(pass, fun_ty) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let TypeData::Signature(s) = artifacts.types.get(sig) else {
        return false;
    };
    if tuple_len(&artifacts.types, s.results()) != 2 {
        return false;
    }
    let first = tuple_at(&artifacts.types, s.results().unwrap(), 0);
    let Some(first_ty) = first.typ(&artifacts.objects) else {
        return false;
    };
    type_is_rows_like(pass, first_ty)
}

fn check_sql_query(pass: &Pass<'_>, assign: &AssignStmt, pending: &mut Pending) {
    if assign.lhs.len() != 2 || assign.rhs.len() != 1 {
        return;
    }
    let Expr::Ident(first) = &assign.lhs[0] else {
        return;
    };
    if first.name != "_" {
        return;
    }
    let Expr::CallExpr(call) = &assign.rhs[0] else {
        return;
    };
    if !query_call_is_rows_query(pass, call) {
        return;
    }
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return;
    };
    let Some(recv_ty) = type_of(pass, &sel.x) else {
        return;
    };
    let Some(recv_t) = node_text(pass, &sel.x) else {
        return;
    };
    if type_has_exec_method(pass, recv_ty) {
        report(
            pending,
            sel.x.pos().0 as u32,
            "sqlQuery",
            format!("use {recv_t}.Exec() if returned result is not needed"),
        );
    } else {
        report(
            pending,
            sel.x.pos().0 as u32,
            "sqlQuery",
            "ignoring Query() rows result may lead to a connection leak",
        );
    }
}

fn type_assert_from_if(stmt: &IfStmt) -> Option<&TypeAssertExpr> {
    let init = stmt.init.as_ref()?;
    let Stmt::AssignStmt(assign) = init.as_ref() else {
        return None;
    };
    if assign.tok != Some(Token::DEFINE) || assign.lhs.len() != 2 || assign.rhs.len() != 1 {
        return None;
    }
    if !matches!(&assign.lhs[0], Expr::Ident(_)) {
        return None;
    }
    if !exprs_equal(&assign.lhs[1], &stmt.cond) {
        return None;
    }
    match &assign.rhs[0] {
        Expr::TypeAssertExpr(a) => Some(a),
        _ => None,
    }
}

/// `countTypeAssertions`. Each `else if` that extends the chain is marked
/// visited as it is counted, and stays so when the chain is given up (0); the
/// one that broke it does not, and starts a chain of its own when reached.
fn count_type_assert_chain<'s>(
    stmt: &'s IfStmt,
    assertion: &'s TypeAssertExpr,
    visited: &mut HashSet<usize>,
) -> usize {
    let mut types: Vec<Option<&Expr>> = vec![assertion.ty.as_deref()];
    let x = &assertion.x;
    let mut count = 1;
    let mut cur = stmt;
    loop {
        let Some(Stmt::IfStmt(else_if)) = cur.else_.as_deref() else {
            return count;
        };
        let Some(next) = type_assert_from_if(else_if) else {
            return count;
        };
        let ty = next.ty.as_deref();
        if types.iter().any(|t| opt_exprs_equal(*t, ty)) {
            return 0;
        }
        types.push(ty);
        if !exprs_equal(x, &next.x) {
            return 0;
        }
        cur = else_if;
        count += 1;
        visited.insert(else_if as *const _ as usize);
    }
}

fn check_type_assert_chain(
    stmt: &IfStmt,
    visited: &mut HashSet<usize>,
    pending: &mut Pending,
) {
    if visited.contains(&(stmt as *const _ as usize)) {
        return;
    }
    let Some(assertion) = type_assert_from_if(stmt) else {
        return;
    };
    if count_type_assert_chain(stmt, assertion, visited) >= 2 {
        report(
            pending,
            stmt.if_.0 as u32,
            "typeAssertChain",
            "rewrite if-else to type switch statement",
        );
    }
}

fn walk_block_for_val_swap(pass: &Pass<'_>, body: &BlockStmt, pending: &mut Pending) {
    check_val_swap(pass, &body.list, pending);
    for s in &body.list {
        match s {
            Stmt::BlockStmt(b) => walk_block_for_val_swap(pass, b, pending),
            Stmt::IfStmt(i) => {
                walk_block_for_val_swap(pass, &i.body, pending);
                if let Some(e) = &i.else_ {
                    match e.as_ref() {
                        Stmt::BlockStmt(b) => walk_block_for_val_swap(pass, b, pending),
                        Stmt::IfStmt(inner) => walk_block_for_val_swap(pass, &inner.body, pending),
                        _ => {}
                    }
                }
            }
            Stmt::ForStmt(f) => walk_block_for_val_swap(pass, &f.body, pending),
            Stmt::RangeStmt(r) => walk_block_for_val_swap(pass, &r.body, pending),
            Stmt::SwitchStmt(sw) => {
                for c in &sw.body.list {
                    if let Stmt::CaseClause(cc) = c {
                        check_val_swap(pass, &cc.body, pending);
                    }
                }
            }
            _ => {}
        }
    }
}

/// `nestingReduce.bodyWidth`'s default.
pub(crate) const DEFAULT_NESTING_REDUCE_BODY_WIDTH: usize = 5;

fn trunc_cast_name(expr: &Expr) -> Option<&str> {
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    let Expr::Ident(id) = call.fun.as_ref() else {
        return None;
    };
    match id.name.as_str() {
        "int8" | "int16" | "int32" | "uint8" | "uint16" | "uint32" => Some(id.name.as_str()),
        _ => None,
    }
}

fn check_truncate_cmp(
    pass: &Pass<'_>,
    bin: &BinaryExpr,
    skip_arch_dependent: bool,
    pending: &mut Pending,
) {
    match bin.op {
        Token::LSS | Token::GTR | Token::LEQ | Token::GEQ | Token::EQL | Token::NEQ => {}
        _ => return,
    }
    if matches!(bin.x.as_ref(), Expr::BasicLit(_)) || matches!(bin.y.as_ref(), Expr::BasicLit(_)) {
        return;
    }
    let left = trunc_cast_name(bin.x.as_ref()).is_some();
    let right = trunc_cast_name(bin.y.as_ref()).is_some();
    match (left, right) {
        (true, false) => check_truncate_cmp_side(
            pass,
            bin.x.as_ref(),
            bin.y.as_ref(),
            skip_arch_dependent,
            pending,
        ),
        (false, true) => check_truncate_cmp_side(
            pass,
            bin.y.as_ref(),
            bin.x.as_ref(),
            skip_arch_dependent,
            pending,
        ),
        _ => {}
    }
}

fn check_truncate_cmp_side(
    pass: &Pass<'_>,
    cast_expr: &Expr,
    other: &Expr,
    skip_arch_dependent: bool,
    pending: &mut Pending,
) {
    let Expr::CallExpr(xcast) = cast_expr else {
        return;
    };
    if xcast.args.len() != 1 {
        return;
    }
    let x = &xcast.args[0];
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let Some(x_typ) = type_of(pass, x) else {
        return;
    };
    let Some(y_typ) = type_of(pass, other) else {
        return;
    };
    let x_under = unalias_readonly(&artifacts.types, x_typ).underlying(&artifacts.types);
    let y_under = unalias_readonly(&artifacts.types, y_typ).underlying(&artifacts.types);
    let TypeData::Basic(xb) = artifacts.types.get(x_under) else {
        return;
    };
    let TypeData::Basic(yb) = artifacts.types.get(y_under) else {
        return;
    };
    if !xb.info().contains(IS_INTEGER) || xb.info().0 != yb.info().0 {
        return;
    }
    let sizes = critic_sizes();
    let xsize = sizes.sizeof(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        x_under,
    );
    let ysize = sizes.sizeof(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        y_under,
    );
    if xsize <= ysize {
        return;
    }
    // `skipArchDependent`, whose go-critic default is true. guff had the
    // default baked in, so `skipArchDependent: false` could not reach the
    // `int` / `uint` / `uintptr` comparisons it exists to surface.
    if skip_arch_dependent {
        match basic_kind(&artifacts.types, x_under) {
            BasicKind::Int | BasicKind::Uint | BasicKind::Uintptr => return,
            _ => {}
        }
    }
    let suggest = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        x_under,
        None,
    );
    report(
        pending,
        cast_expr.pos().0 as u32,
        "truncateCmp",
        format!(
            "truncation in comparison {}->{} bit; cast the other operand to {suggest} instead",
            xsize * 8,
            ysize * 8
        ),
    );
}

fn receiver_type_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::StarExpr(s) => receiver_type_name(&s.x),
        Expr::Ident(id) => Some(id.name.as_str()),
        Expr::IndexExpr(ix) => receiver_type_name(&ix.x),
        Expr::IndexListExpr(ix) => receiver_type_name(&ix.x),
        _ => None,
    }
}

fn check_type_def_first(file: &File, pending: &mut Pending) {
    let mut tracked: HashSet<String> = HashSet::new();
    for decl in &file.decls {
        match decl {
            Decl::FuncDecl(f) => {
                let Some(recv) = &f.recv else {
                    continue;
                };
                let Some(field) = recv.list.first() else {
                    continue;
                };
                let Some(ty) = &field.ty else {
                    continue;
                };
                if let Some(name) = receiver_type_name(ty) {
                    tracked.insert(name.to_string());
                }
            }
            Decl::GenDecl(g) if g.tok == Some(Token::TYPE) => {
                for spec in &g.specs {
                    let Spec::TypeSpec(ts) = spec else {
                        continue;
                    };
                    if tracked.contains(&ts.name.name) {
                        report(
                            pending,
                            g.tok_pos.0 as u32,
                            "typeDefFirst",
                            format!(
                                "definition of type '{}' should appear before its methods",
                                ts.name.name
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

/// `deferInLoopChecker`: an `ast.Inspect` over the function body. A `for` or
/// `range` puts everything below it — header included — inside a loop, and a
/// function literal, wherever it is written, starts over outside of one.
fn check_defer_in_loop(root: NodeRef<'_>, in_for: bool, pending: &mut Pending) {
    walk::preorder_prune(root, |n| {
        match n {
            NodeRef::DeferStmt(d) if in_for => report(
                pending,
                d.defer_.0 as u32,
                "deferInLoop",
                "Possible resource leak, 'defer' is called in the 'for' loop",
            ),
            NodeRef::ForStmt(_) | NodeRef::RangeStmt(_) if !in_for => {
                check_defer_in_loop(n, true, pending);
                return false;
            }
            NodeRef::FuncLit(fl) => {
                check_defer_in_loop(NodeRef::BlockStmt(&fl.body), false, pending);
                return false;
            }
            _ => {}
        }
        true
    });
}

fn check_hex_literal(lit: &BasicLit, pending: &mut Pending) {
    if lit.kind != Some(Token::INT) || lit.value.len() < 3 {
        return;
    }
    if lit.value.starts_with("0X") {
        let suggest = format!("0x{}", &lit.value[2..]);
        report(
            pending,
            lit.pos().0 as u32,
            "hexLiteral",
            format!("prefer 0x over 0X, s/{}/{suggest}/", lit.value),
        );
        return;
    }
    if !lit.value.starts_with("0x") {
        return;
    }
    let digits = &lit.value[2..];
    let lower = digits.to_ascii_lowercase();
    let upper = digits.to_ascii_uppercase();
    if digits != lower.as_str() && digits != upper.as_str() {
        report(
            pending,
            lit.pos().0 as u32,
            "hexLiteral",
            "don't mix hex literal letter digits casing",
        );
    }
}

fn check_nesting_reduce_for(body: &BlockStmt, body_width: usize, pending: &mut Pending) {
    if body.list.len() != 1 {
        return;
    }
    let Stmt::IfStmt(ifs) = &body.list[0] else {
        return;
    };
    if ifs.else_.is_some() {
        return;
    }
    if ifs.body.list.len() >= body_width {
        report(
            pending,
            ifs.if_.0 as u32,
            "nestingReduce",
            "invert if cond, replace body with `continue`, move old body after the statement",
        );
    }
}

fn check_todo_comment_without_detail(cg: &CommentGroup, pending: &mut Pending) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(?://|/\*)?\s*(TODO|FIX|FIXME|BUG)\s*(?:\*/)?$").expect("todo regex")
    });
    for c in &cg.list {
        if re.is_match(&c.text) {
            report(
                pending,
                c.pos().0 as u32,
                "todoCommentWithoutDetail",
                "may want to add detail/assignee to this TODO/FIXME/BUG comment",
            );
            break;
        }
    }
}

fn check_doc_stub(file: &File, pending: &mut Pending) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)^\.\.\.$|^\.$|^xxx\.?$|^whatever\.?$").expect("doc stub regex")
    });
    for decl in &file.decls {
        match decl {
            Decl::FuncDecl(f) => {
                // Upstream warns on the declaration node: `ast.FuncDecl.Pos()`
                // is the `func` keyword. (`ast.TypeSpec.Pos()` below is the
                // name, so the two arms legitimately differ.)
                visit_doc_stub(
                    f.ty.pos().0 as u32,
                    &f.name.name,
                    f.doc.as_ref(),
                    false,
                    re,
                    pending,
                );
            }
            Decl::GenDecl(g) if g.tok == Some(Token::TYPE) => {
                if g.specs.len() == 1 {
                    if let Spec::TypeSpec(ts) = &g.specs[0] {
                        visit_doc_stub(
                            ts.name.pos().0 as u32,
                            &ts.name.name,
                            g.doc.as_ref().or(ts.doc.as_ref()),
                            true,
                            re,
                            pending,
                        );
                    }
                }
                for spec in &g.specs {
                    let Spec::TypeSpec(ts) = spec else {
                        continue;
                    };
                    visit_doc_stub(
                        ts.name.pos().0 as u32,
                        &ts.name.name,
                        ts.doc.as_ref(),
                        true,
                        re,
                        pending,
                    );
                }
            }
            _ => {}
        }
    }
}

fn visit_doc_stub(
    pos: u32,
    sym: &str,
    doc: Option<&CommentGroup>,
    article: bool,
    re: &Regex,
    pending: &mut Pending,
) {
    if !is_exported(sym) {
        return;
    }
    let Some(doc) = doc else {
        return;
    };
    let Some(first) = doc.list.first() else {
        return;
    };
    let Some(rest) = first.text.strip_prefix("//") else {
        return;
    };
    let mut line = rest.trim();
    if article {
        for a in ["The ", "An ", "A "] {
            if let Some(stripped) = line.strip_prefix(a) {
                line = stripped;
                break;
            }
        }
    }
    let Some(after_name) = line.strip_prefix(sym) else {
        return;
    };
    let after = after_name.trim();
    if re.is_match(after) {
        report(
            pending,
            pos,
            "docStub",
            "silencing go lint doc-comment warnings is unadvised",
        );
    }
}

fn block_has_definitions(block: &BlockStmt) -> bool {
    for stmt in &block.list {
        match stmt {
            Stmt::AssignStmt(a) if a.tok == Some(Token::DEFINE) => return true,
            Stmt::DeclStmt(d) => {
                if let Decl::GenDecl(g) = &d.decl {
                    if !g.specs.is_empty() {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

fn check_unnecessary_block_in_list(stmts: &[Stmt], pending: &mut Pending) {
    for stmt in stmts {
        if let Stmt::BlockStmt(b) = stmt {
            if !block_has_definitions(b) {
                report(
                    pending,
                    b.lbrace.0 as u32,
                    "unnecessaryBlock",
                    "block doesn't have definitions, can be simply deleted",
                );
            }
        }
    }
}

fn check_unnecessary_block_case(body: &[Stmt], pending: &mut Pending) {
    if body.len() == 1 {
        if let Stmt::BlockStmt(b) = &body[0] {
            report(
                pending,
                b.lbrace.0 as u32,
                "unnecessaryBlock",
                "case statement doesn't require a block statement",
            );
            return;
        }
    }
    check_unnecessary_block_in_list(body, pending);
}

fn check_sloppy_reassign(nodes: &CommentedNodes<'_, '_>, ifs: &IfStmt, pending: &mut Pending) {
    let Some(init) = &ifs.init else {
        return;
    };
    let Stmt::AssignStmt(assign) = init.as_ref() else {
        return;
    };
    if assign.tok != Some(Token::ASSIGN) {
        return;
    }
    if assign.lhs.len() != 1 || assign.rhs.len() != 1 {
        return;
    }
    if ifs.body.list.len() != 1 {
        return;
    }
    let Expr::Ident(re_assigned) = &assign.lhs[0] else {
        return;
    };
    let cond_ok = match &ifs.cond {
        Expr::BinaryExpr(b)
            if b.op == Token::NEQ
                && matches!(b.x.as_ref(), Expr::Ident(id) if id.name == re_assigned.name)
                && matches!(b.y.as_ref(), Expr::Ident(id) if id.name == "nil") =>
        {
            true
        }
        _ => false,
    };
    if !cond_ok {
        return;
    }
    let Stmt::ReturnStmt(ret) = &ifs.body.list[0] else {
        return;
    };
    let returns_err = ret
        .results
        .iter()
        .any(|r| matches!(r, Expr::Ident(id) if id.name == re_assigned.name));
    if !returns_err {
        return;
    }
    // `suggest := astcopy.AssignStmt(assign); suggest.Tok = token.DEFINE`,
    // printed whole by astfmt: a multi-line right-hand side keeps its breaks.
    let define = |a: &AssignStmt| {
        Stmt::AssignStmt(AssignStmt {
            tok: Some(Token::DEFINE),
            ..a.clone()
        })
    };
    let (pos, end) = (init.pos(), init.end());
    let twin = nodes.twin(
        pos,
        end,
        |n| match n {
            NodeRef::AssignStmt(a) => Some((a.lhs.first()?.pos(), a.rhs.last()?.end())),
            _ => None,
        },
        |n| match n {
            NodeRef::AssignStmt(a) => Some(define(a)),
            _ => None,
        },
    );
    let suggest = match twin {
        Some((fset, st)) => print_node(fset, PrintNode::Stmt(&st)),
        None => node_text_stmt(nodes.pass, &define(assign)),
    };
    let Some(suggest) = suggest else {
        return;
    };
    report(
        pending,
        assign_pos(assign),
        "sloppyReassign",
        format!(
            "re-assignment to `{}` can be replaced with `{suggest}`",
            re_assigned.name
        ),
    );
}

fn is_slice_type_named(expr: &Expr, elt: &str) -> bool {
    let Expr::ArrayType(at) = expr else {
        return false;
    };
    if at.len.is_some() {
        return false;
    }
    matches!(at.elt.as_ref(), Expr::Ident(id) if id.name == elt)
}

fn is_string_conv(expr: &Expr) -> Option<&Expr> {
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    if call.args.len() != 1 {
        return None;
    }
    match call.fun.as_ref() {
        Expr::Ident(id) if id.name == "string" => Some(&call.args[0]),
        _ => None,
    }
}

fn is_byte_slice_conv(expr: &Expr) -> Option<&Expr> {
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    if call.args.len() != 1 {
        return None;
    }
    // Every caller is a rules.go pattern spelled `[]byte($s)`, and gogrep
    // matches the type expression as syntax: `[]uint8(s)` is another pattern.
    if is_slice_type_named(&call.fun, "byte") {
        Some(&call.args[0])
    } else {
        None
    }
}

fn is_rune_slice_conv(expr: &Expr) -> Option<&Expr> {
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    if call.args.len() != 1 {
        return None;
    }
    if is_slice_type_named(&call.fun, "rune") {
        Some(&call.args[0])
    } else {
        None
    }
}

fn is_nil_ident(expr: &Expr) -> bool {
    matches!(expr, Expr::Ident(id) if id.name == "nil")
}

fn is_os_path_separator_string_conv(expr: &Expr) -> bool {
    let Expr::CallExpr(call) = expr else {
        return false;
    };
    if call.args.len() != 1 {
        return false;
    }
    let Expr::Ident(fun) = call.fun.as_ref() else {
        return false;
    };
    if fun.name != "string" {
        return false;
    }
    matches!(
        call_qualified_name_of_expr(&call.args[0]).as_deref(),
        Some("os.PathSeparator")
    )
}

/// go-critic's `Where(m["b"].Type.Is("[]byte"))` — `types.Identical` against
/// `[]byte`, so a named type over a byte slice does not qualify and neither
/// does anything else.
///
/// The three `stringXbytes` rules that carry this `Where` used to accept any
/// identifier or selector as a fallback for it. That is not a weaker type test,
/// it is no type test at all for the shapes the rule actually meets:
/// `string(attr.Key) == string(semconv.HTTPResponseStatusCodeKey)` compares two
/// `attribute.Key`, a named *string* type, and jaeger has three of them.
fn is_byte_slice_typed(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    // typematch's `opSlice` asserts `*types.Slice` on the recorded type with
    // no unaliasing (`type B = []byte` does not match); the element is a
    // builtin pattern, compared by `xtypes.Identical`, which does unalias.
    let TypeData::Slice(slice) = artifacts.types.get(typ) else {
        return false;
    };
    let elem = unalias_readonly(&artifacts.types, slice.elem());
    match artifacts.types.get(elem) {
        TypeData::Basic(b) => matches!(b.kind(), BasicKind::Uint8 | BasicKind::UntypedInt),
        _ => false,
    }
}

/// go-critic `stringXbytes` Where: `m["re"].Type.Is("*regexp.Regexp")` (stdlib only).
fn is_stdlib_regexp_recv(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let rendered = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    );
    rendered == "*regexp.Regexp"
}

fn check_http_no_body(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    let nil_idx = match name {
        "http.NewRequest" | "net/http.NewRequest" if call.args.len() == 3 => 2,
        "http.NewRequestWithContext" | "net/http.NewRequestWithContext" if call.args.len() == 4 => {
            3
        }
        "httptest.NewRequest" | "net/http/httptest.NewRequest" if call.args.len() == 3 => 2,
        _ => return,
    };
    if !is_nil_ident(&call.args[nil_idx]) && !code::is_nil(pass, &call.args[nil_idx]) {
        return;
    }
    // `Suggest("http.NewRequest($method, $url, http.NoBody)")` — the whole call
    // is replaced, not just the nil argument. A narrower span would produce the
    // same bytes here and a different conflict set elsewhere. The callee is the
    // template's literal text, the captures are the source as written.
    let fun_t = match nil_idx {
        3 => "http.NewRequestWithContext",
        _ if name.ends_with("httptest.NewRequest") => "httptest.NewRequest",
        _ => "http.NewRequest",
    };
    let rendered: Option<Vec<String>> = call
        .args
        .iter()
        .enumerate()
        .map(|(i, a)| if i == nil_idx { Some("http.NoBody".to_string()) } else { rule_text(pass, a) })
        .collect();
    match rendered {
        Some(args) => report_fix(
            pending,
            call.fun.pos().0 as u32,
            "httpNoBody",
            "http.NoBody should be preferred to the nil request body",
            call.pos().0 as u32,
            call.end().0 as u32,
            format!("{fun_t}({})", args.join(", ")),
        ),
        None => report(
            pending,
            call.fun.pos().0 as u32,
            "httpNoBody",
            "http.NoBody should be preferred to the nil request body",
        ),
    }
}

fn check_prefer_decode_rune(pass: &Pass<'_>, ix: &IndexExpr, pending: &mut Pending) {
    if !gogrep_int_lit(&ix.index, 0) {
        return;
    }
    let Some(s) = is_rune_slice_conv(&ix.x) else {
        return;
    };
    if !is_string_typed(pass, s) {
        return;
    }
    // `Report("consider replacing $$ with utf8.DecodeRuneInString($s)")`: both
    // as written, each cut to `<...>`.
    let Some(s_t) = rule_msg(pass, s) else {
        return;
    };
    let Some(whole) = rule_msg(pass, &Expr::IndexExpr(ix.clone())) else {
        return;
    };
    report(
        pending,
        ix.x.pos().0 as u32,
        "preferDecodeRune",
        format!("consider replacing {whole} with utf8.DecodeRuneInString({s_t})"),
    );
}

fn check_prefer_write_byte(pass: &Pass<'_>, call: &CallExpr, pending: &mut Pending) {
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return;
    };
    if sel.sel.name != "WriteRune" || call.args.len() != 1 {
        return;
    }
    let Expr::BasicLit(lit) = &call.args[0] else {
        return;
    };
    if lit.kind != Some(Token::CHAR) {
        return;
    }
    let value = make_from_literal(&lit.value, Token::CHAR, 0);
    let (rune, exact) = int64_val(&value);
    if !exact || !(0..0x80).contains(&rune) {
        return;
    }

    let Some(receiver_type) = type_of(pass, &sel.x) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let mut types = artifacts.types.clone();
    let LookupResult::Found { obj, .. } = lookup_field_or_method(
        &mut types,
        &artifacts.objects,
        &artifacts.packages,
        receiver_type,
        false, // method set of declared type (Implements io.ByteWriter)
        None,
        "WriteByte",
    ) else {
        return;
    };
    let ObjectData::Func(method) = artifacts.objects.get(obj) else {
        return;
    };
    let Some(method_type) = method.typ() else {
        return;
    };
    let TypeData::Signature(sig) = artifacts.types.get(method_type) else {
        return;
    };
    if tuple_len(&artifacts.types, sig.params()) != 1
        || tuple_len(&artifacts.types, sig.results()) != 1
    {
        return;
    }
    let param = tuple_at(&artifacts.types, sig.params().unwrap(), 0);
    let result = tuple_at(&artifacts.types, sig.results().unwrap(), 0);
    let Some(param_type) = param.typ(&artifacts.objects) else {
        return;
    };
    let Some(result_type) = result.typ(&artifacts.objects) else {
        return;
    };
    if basic_kind(&artifacts.types, param_type) != BasicKind::Uint8
        || type_string(
            &artifacts.types,
            &artifacts.objects,
            &artifacts.packages,
            result_type,
            None,
        ) != "error"
    {
        return;
    }

    // `$w` takes `fixedText` (`&buf.WriteByte` is written `buf.WriteByte`).
    let receiver = ruleguard_capture(pass, &sel.x, true)
        .map(|t| ruleguard_truncate(&t))
        .unwrap_or_else(|| "writer".to_string());
    let rune = rule_msg(pass, &call.args[0]).unwrap_or_else(|| lit.value.clone());
    report(
        pending,
        call.fun.pos().0 as u32,
        "preferWriteByte",
        format!("consider writing single byte rune {rune} with {receiver}.WriteByte({rune})"),
    );
}

fn check_index_alloc(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "strings.Index" && !name.ends_with("/strings.Index") {
        return;
    }
    if call.args.len() != 2 {
        return;
    }
    let Some(x) = is_string_conv(&call.args[0]) else {
        return;
    };
    // `Where(m["x"].Pure && m["y"].Pure)`.
    if !is_pure(pass, x) || !is_pure(pass, &call.args[1]) {
        return;
    }
    // `Report("consider replacing $$ with bytes.Index($x, []byte($y))")`:
    // every capture as written, cut to `<...>`.
    let Some(x_t) = rule_msg(pass, x) else {
        return;
    };
    let Some(y_t) = rule_msg(pass, &call.args[1]) else {
        return;
    };
    let Some(whole) = rule_msg(pass, &Expr::CallExpr(call.clone())) else {
        return;
    };
    report(
        pending,
        call.fun.pos().0 as u32,
        "indexAlloc",
        format!("consider replacing {whole} with bytes.Index({x_t}, []byte({y_t}))"),
    );
}

fn check_string_xbytes(pass: &Pass<'_>, n: NodeRef<'_>, pending: &mut Pending) {
    match n {
        NodeRef::CallExpr(call) => {
            // copy(_, []byte(s))
            let is_copy = match call.fun.as_ref() {
                Expr::Ident(id) => id.name == "copy",
                _ => false,
            };
            if is_copy && call.args.len() == 2 {
                if let Some(s) = is_byte_slice_conv(&call.args[1]) {
                    // Report("can simplify `[]byte($s)` to `$s`")
                    if let Some(s_t) = rule_msg(pass, s) {
                        report(
                            pending,
                            call.fun.pos().0 as u32,
                            "stringXbytes",
                            format!("can simplify `[]byte({s_t})` to `{s_t}`"),
                        );
                    }
                }
            }
            // len(string(b))
            if matches!(call.fun.as_ref(), Expr::Ident(id) if id.name == "len")
                && call.args.len() == 1
            {
                if let Some(b) = is_string_conv(&call.args[0]) {
                    if is_byte_slice_typed(pass, b) {
                        // Suggest(`len($b)`), no Report — golangci renders a
                        // suggestion-only rule as `suggestion: <replacement>`.
                        if let Some((b_m, b_t)) = rule_pair(pass, b) {
                            report_fix(
                                pending,
                                call.fun.pos().0 as u32,
                                "stringXbytes",
                                format!("suggestion: len({b_m})"),
                                call.pos().0 as u32,
                                call.end().0 as u32,
                                format!("len({b_t})"),
                            );
                        }
                    }
                }
            }
            // $re.Match([]byte($s)) and friends — go-critic requires
            // `*regexp.Regexp` (stdlib). Forks like github.com/grafana/regexp
            // share the API but must not match.
            if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
                if matches!(
                    sel.sel.name.as_str(),
                    "Match" | "FindIndex" | "FindAllIndex"
                ) && !call.args.is_empty()
                {
                    if let Some(s) = is_byte_slice_conv(&call.args[0]) {
                        // `Where(m["re"].Type.Is(`*regexp.Regexp`) &&
                        //     m["s"].Type.Is(`string`))`.
                        if is_stdlib_regexp_recv(pass, &sel.x) && is_string_typed(pass, s) {
                            let method = match sel.sel.name.as_str() {
                                "Match" => "MatchString",
                                "FindIndex" => "FindStringIndex",
                                "FindAllIndex" => "FindAllStringIndex",
                                _ => unreachable!(),
                            };
                            // Suggest(`$re.<method>($s)`) — FindAllIndex also
                            // carries the trailing `$n` operand.
                            let rest: Option<Vec<(String, String)>> =
                                call.args[1..].iter().map(|a| rule_pair(pass, a)).collect();
                            if let (Some(re_t), Some(s_t), Some(rest)) =
                                (rule_pair(pass, &sel.x), rule_pair(pass, s), rest)
                            {
                                let mut args = vec![s_t];
                                args.extend(rest);
                                let (msg, fix): (Vec<_>, Vec<_>) = args.into_iter().unzip();
                                report_fix(
                                    pending,
                                    call.pos().0 as u32,
                                    "stringXbytes",
                                    format!("suggestion: {}.{method}({})", re_t.0, msg.join(", ")),
                                    call.pos().0 as u32,
                                    call.end().0 as u32,
                                    format!("{}.{method}({})", re_t.1, fix.join(", ")),
                                );
                            }
                        }
                    }
                }
            }
        }
        NodeRef::BinaryExpr(bin) => {
            // string(b) == "" / != ""
            if matches!(bin.op, Token::EQL | Token::NEQ) {
                if let (Some(b), true) = (is_string_conv(&bin.x), is_string_lit_empty(&bin.y)) {
                    if is_byte_slice_typed(pass, b) {
                        let op = if bin.op == Token::EQL { "==" } else { "!=" };
                        // Suggest(`len($b) == 0`) / Suggest(`len($b) != 0`).
                        if let Some((b_m, b_t)) = rule_pair(pass, b) {
                            report_fix(
                                pending,
                                bin.x.pos().0 as u32,
                                "stringXbytes",
                                format!("suggestion: len({b_m}) {op} 0"),
                                bin.x.pos().0 as u32,
                                bin.y.end().0 as u32,
                                format!("len({b_t}) {op} 0"),
                            );
                        }
                    }
                }
            }
            // string(x) == string(y) for []byte
            if matches!(bin.op, Token::EQL | Token::NEQ) {
                if let (Some(x), Some(y)) = (is_string_conv(&bin.x), is_string_conv(&bin.y)) {
                    if is_byte_slice_typed(pass, x) && is_byte_slice_typed(pass, y) {
                        // Suggest(`bytes.Equal($x, $y)`) / `!bytes.Equal(...)`.
                        let bang = if bin.op == Token::EQL { "" } else { "!" };
                        if let (Some((x_m, x_t)), Some((y_m, y_t))) = (rule_pair(pass, x), rule_pair(pass, y)) {
                            report_fix(
                                pending,
                                bin.x.pos().0 as u32,
                                "stringXbytes",
                                format!("suggestion: {bang}bytes.Equal({x_m}, {y_m})"),
                                bin.x.pos().0 as u32,
                                bin.y.end().0 as u32,
                                format!("{bang}bytes.Equal({x_t}, {y_t})"),
                            );
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn is_string_lit_empty(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::BasicLit(lit)
            if lit.kind == Some(Token::STRING) && (lit.value == "\"\"" || lit.value == "``")
    )
}

fn check_prefer_filepath_join(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    if bin.op != Token::ADD {
        return;
    }
    let Expr::BinaryExpr(left) = bin.x.as_ref() else {
        return;
    };
    if left.op != Token::ADD {
        return;
    }
    if !is_os_path_separator_string_conv(&left.y) {
        return;
    }
    if !is_string_typed(pass, &left.x) || !is_string_typed(pass, &bin.y) {
        return;
    }
    let Some((x_m, x_t)) = rule_pair(pass, &left.x) else {
        return;
    };
    let Some((y_m, y_t)) = rule_pair(pass, &bin.y) else {
        return;
    };
    // Report("filepath.Join($x, $y) should be preferred to the $$"): captures
    // as written and cut to `<...>`; the Suggest fix is not cut.
    let Some(whole) = rule_msg(pass, &Expr::BinaryExpr(bin.clone())) else {
        return;
    };
    report_fix(
        pending,
        bin.x.pos().0 as u32,
        "preferFilepathJoin",
        format!("filepath.Join({x_m}, {y_m}) should be preferred to the {whole}"),
        bin.x.pos().0 as u32,
        bin.y.end().0 as u32,
        format!("filepath.Join({x_t}, {y_t})"),
    );
}

fn check_strings_compare(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    let call = match bin.x.as_ref() {
        Expr::CallExpr(c) => c,
        _ => return,
    };
    let Some(name) = code::call_name(pass, &call.fun).or_else(|| call_qualified_name(call)) else {
        return;
    };
    if name != "strings.Compare" && !name.ends_with("/strings.Compare") {
        return;
    }
    if call.args.len() != 2 {
        return;
    }
    // The captures are the source as written; the message cuts them to
    // `<...>`, the fix does not. The literals compare by value.
    let Some((m1, s1)) = rule_pair(pass, &call.args[0]) else {
        return;
    };
    let Some((m2, s2)) = rule_pair(pass, &call.args[1]) else {
        return;
    };
    let op = match bin.op {
        Token::EQL if gogrep_int_lit(&bin.y, 0) => "==",
        Token::EQL if gogrep_int_lit(&bin.y, -1) => "<",
        Token::EQL if gogrep_int_lit(&bin.y, 1) => ">",
        Token::LSS if gogrep_int_lit(&bin.y, 0) => "<",
        Token::GTR if gogrep_int_lit(&bin.y, 0) => ">",
        _ => return,
    };
    let suggest = format!("{s1} {op} {s2}");
    // Every arm is `Suggest`-only upstream. The span is the whole comparison,
    // not the `strings.Compare` call: ruleguard fixes run from the matched
    // node's `Pos()` to its `End()` (runner.go:357), and a narrower span would
    // stop overlapping its neighbours — which is what decides whether
    // gocritic's edits conflict and drop (COMPAT-HARDENING 続き 76).
    report_fix(
        pending,
        bin.x.pos().0 as u32,
        "stringsCompare",
        format!("suggestion: {m1} {op} {m2}"),
        bin.x.pos().0 as u32,
        bin.y.end().0 as u32,
        suggest,
    );
}

/// The single element of a `[]byte{$x}` composite literal, the type written
/// `[]byte` exactly as the rules spell it (gogrep matches type expressions as
/// syntax: `[]uint8{0}` is a different pattern).
fn byte_slice_lit_single(expr: &Expr) -> Option<&Expr> {
    let Expr::CompositeLit(lit) = expr else {
        return None;
    };
    if lit.elts.len() != 1 || matches!(lit.elts[0], Expr::KeyValueExpr(_)) {
        return None;
    }
    if !lit.ty.as_ref().is_some_and(|t| is_slice_type_named(t, "byte")) {
        return None;
    }
    Some(&lit.elts[0])
}

/// go-critic's `zeroByteRepeat`:
///
/// ```text
/// m.Match(`bytes.Repeat([]byte{0}, $x)`).
///     Report("avoid bytes.Repeat([]byte{0}, $x); consider using make([]byte, $x) instead").
///     Suggest(`make([]byte, $x)`)
/// m.Match(`bytes.Repeat([]byte{$x}, $n)`).
///     Where(m["x"].Const && m["x"].Value.Int() == 0).
///     Report("avoid bytes.Repeat with a const 0; use make([]byte, $n) instead").
///     Suggest(`make([]byte, $n)`)
/// ```
///
/// The first rule's `0` is a literal compared by value (`0x0` is it); the
/// second takes any integer constant that is zero (`const zero = 0`), which
/// guff did not have. Captures are the source as written, cut to `<...>` in
/// the message only.
fn check_zero_byte_repeat(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "bytes.Repeat" || !is_bare_pkg_selector_call(call) {
        return;
    }
    if call.args.len() != 2 || call.ellipsis.is_valid() {
        return;
    }
    let Some(elt) = byte_slice_lit_single(&call.args[0]) else {
        return;
    };
    let literal = gogrep_int_lit(elt, 0);
    if !literal && !code::is_integer_constant(pass, elt, 0) {
        return;
    }
    let Some((n_m, n_t)) = rule_pair(pass, &call.args[1]) else {
        return;
    };
    let msg = if literal {
        format!("avoid bytes.Repeat([]byte{{0}}, {n_m}); consider using make([]byte, {n_m}) instead")
    } else {
        format!("avoid bytes.Repeat with a const 0; use make([]byte, {n_m}) instead")
    };
    report_fix(
        pending,
        call.fun.pos().0 as u32,
        "zeroByteRepeat",
        msg,
        call.pos().0 as u32,
        call.end().0 as u32,
        format!("make([]byte, {n_t})"),
    );
}

fn check_bad_sorting(pass: &Pass<'_>, assign: &AssignStmt, pending: &mut Pending) {
    if assign.tok != Some(Token::ASSIGN) {
        return;
    }
    if assign.lhs.len() != 1 || assign.rhs.len() != 1 {
        return;
    }
    let Expr::CallExpr(call) = &assign.rhs[0] else {
        return;
    };
    if call.args.len() != 1 || !exprs_equal(&assign.lhs[0], &call.args[0]) {
        return;
    }
    let Some(name) = code::call_name(pass, &call.fun).or_else(|| call_qualified_name(call)) else {
        return;
    };
    let (needle, suggest) = if name.ends_with("sort.IntSlice") || name == "sort.IntSlice" {
        ("sort.IntSlice", "sort.Ints")
    } else if name.ends_with("sort.Float64Slice") || name == "sort.Float64Slice" {
        ("sort.Float64Slice", "sort.Float64s")
    } else if name.ends_with("sort.StringSlice") || name == "sort.StringSlice" {
        ("sort.StringSlice", "sort.Strings")
    } else {
        return;
    };
    // The matched node is the whole `$x = sort.StringSlice($x)`, so the
    // replacement swallows the assignment: `sort.Strings($x)` on its own. Same
    // shape as SA4029 (続き 70), and the span runs lhs start .. rhs end.
    let arg = rule_text(pass, &call.args[0]).unwrap_or_default();
    report_fix(
        pending,
        assign_pos(assign),
        "badSorting",
        format!("suspicious {needle} usage, maybe {suggest} was intended?"),
        assign_pos(assign),
        assign.rhs[0].end().0 as u32,
        format!("{suggest}({arg})"),
    );
}

fn check_slice_clear(fs: &ForStmt, pending: &mut Pending) {
    // for i := 0; i < len(xs); i++ { xs[i] = 0 }
    let Some(init) = fs.init.as_deref() else {
        return;
    };
    let Stmt::AssignStmt(init_as) = init else {
        return;
    };
    if init_as.lhs.len() != 1 || init_as.rhs.len() != 1 || !is_int_lit(&init_as.rhs[0], 0) {
        return;
    }
    let Expr::Ident(i_id) = &init_as.lhs[0] else {
        return;
    };
    let Some(cond) = fs.cond.as_ref() else {
        return;
    };
    let Expr::BinaryExpr(cond_bin) = cond else {
        return;
    };
    if cond_bin.op != Token::LSS {
        return;
    }
    if !matches!(cond_bin.x.as_ref(), Expr::Ident(id) if id.name == i_id.name) {
        return;
    }
    let Some(xs) = len_arg(&cond_bin.y) else {
        return;
    };
    let Some(post) = fs.post.as_deref() else {
        return;
    };
    let post_ok = match post {
        Stmt::IncDecStmt(inc) => {
            inc.tok == Token::INC && matches!(&inc.x, Expr::Ident(id) if id.name == i_id.name)
        }
        _ => false,
    };
    if !post_ok {
        return;
    }
    if fs.body.list.len() != 1 {
        return;
    }
    let Stmt::AssignStmt(body_as) = &fs.body.list[0] else {
        return;
    };
    if body_as.lhs.len() != 1 || body_as.rhs.len() != 1 || !is_int_lit(&body_as.rhs[0], 0) {
        return;
    }
    let Expr::IndexExpr(ix) = &body_as.lhs[0] else {
        return;
    };
    if !exprs_equal(&ix.x, xs) {
        return;
    }
    if !matches!(ix.index.as_ref(), Expr::Ident(id) if id.name == i_id.name) {
        return;
    }
    report(
        pending,
        fs.for_.0 as u32,
        "sliceClear",
        "rewrite as for-range so compiler can recognize this pattern",
    );
}

const SPRINT_FNS: &[&str] = &["fmt.Sprint", "fmt.Sprintf", "fmt.Sprintln"];

fn method_result_count(pass: &Pass<'_>, typ: TypeId, name: &str) -> Option<usize> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let mut types = artifacts.types.clone();
    let resolved = unalias_readonly(&artifacts.types, typ);
    match lookup_field_or_method(
        &mut types,
        &artifacts.objects,
        &artifacts.packages,
        resolved,
        // `addressable = false`: the three callers all stand in for
        // `m["x"].Type.Implements(…)`, and `types.Implements` asks for the
        // method set of the type *as written*. A `WriteString` or a `String`
        // with a pointer receiver is not in `bytes.Buffer`'s method set, only
        // in `*bytes.Buffer`'s — so `var b bytes.Buffer; b.Write([]byte(s))`
        // is not a `preferStringWriter` finding however addressable `b` is.
        // fiber's `testConn` holds its buffers by value and drew one.
        false,
        None,
        name,
    ) {
        LookupResult::Found { obj, .. }
            if matches!(artifacts.objects.get(obj), ObjectData::Func(_)) =>
        {
            let sig = obj.typ(&artifacts.objects)?;
            let results = signature_results(&artifacts.types, sig);
            Some(tuple_len(&artifacts.types, results))
        }
        _ => None,
    }
}

fn implements_writer_arity(pass: &Pass<'_>, recv: &Expr) -> bool {
    let Some(typ) = type_of(pass, recv) else {
        return false;
    };
    method_result_count(pass, typ, "Write") == Some(2)
}

fn implements_string_writer_arity(pass: &Pass<'_>, recv: &Expr) -> bool {
    let Some(typ) = type_of(pass, recv) else {
        return false;
    };
    method_result_count(pass, typ, "WriteString") == Some(2)
}

fn sprint_to_fprint(name: &str) -> Option<&'static str> {
    match name {
        "fmt.Sprint" => Some("Fprint"),
        "fmt.Sprintf" => Some("Fprintf"),
        "fmt.Sprintln" => Some("Fprintln"),
        _ => None,
    }
}

fn is_fmt_sprint_call<'a>(pass: &Pass<'_>, expr: &'a Expr) -> Option<(&'static str, &'a [Expr])> {
    let Expr::CallExpr(inner) = expr else {
        return None;
    };
    if !code::is_call_to_any(pass, inner, SPRINT_FNS) {
        return None;
    }
    let name = code::call_name(pass, &inner.fun)?;
    let fprint = sprint_to_fprint(&name)?;
    Some((fprint, &inner.args))
}

/// Render the `$args` capture of the `fmt.Sprint*` operand — upstream splices
/// the variadic match straight into `fmt.Fprint*($w, $args)`, so an empty
/// capture really does leave a dangling `, `.
///
/// A `$*args` capture is a node slice, and ruleguard's `nodeText` of a slice is
/// the source from its first node's start to its last node's end: line breaks
/// and comments between the arguments stay as written.
fn fprint_args(pass: &Pass<'_>, args: &[Expr]) -> String {
    let (Some(first), Some(last)) = (args.first(), args.last()) else {
        return String::new();
    };
    source_between(pass, first.pos(), last.end()).unwrap_or_else(|| {
        args.iter()
            .map(|a| node_text(pass, a).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// One `$x` of a ruleguard template, as `renderMessage` writes it: the source
/// text ([`rule_text`]), minus the `&` of `&x` when the template continues with
/// `.` (`fixedText`: `$w.WriteString` on `&buf` is `buf.WriteString`).
fn ruleguard_capture(pass: &Pass<'_>, e: &Expr, before_dot: bool) -> Option<String> {
    let text = rule_text(pass, e)?;
    if before_dot {
        if let Expr::UnaryExpr(u) = e {
            if u.op == Token::AND
                && matches!(u.x.as_ref(), Expr::Ident(_) | Expr::IndexExpr(_) | Expr::SelectorExpr(_))
            {
                return Some(text.strip_prefix('&').unwrap_or(&text).to_string());
            }
        }
    }
    Some(text)
}

fn check_prefer_fprint(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    // Every arm suggests `fmt.Fprint*($w, $args)` over the whole call. The
    // message quotes the captures (and `$$`) cut to `<...>`; the fix does not.
    let emit = |pending: &mut Pending, w: &Expr, fprint: &str, args: &[Expr], report_whole: bool| {
        let Some(w_t) = ruleguard_capture(pass, w, false) else {
            return;
        };
        let args_t = fprint_args(pass, args);
        let t = ruleguard_truncate;
        let msg = if report_whole {
            let whole = call_text(pass, call).unwrap_or_default();
            format!("fmt.{fprint}({}, {}) should be preferred to the {}", t(&w_t), t(&args_t), t(&whole))
        } else {
            format!("suggestion: fmt.{fprint}({}, {})", t(&w_t), t(&args_t))
        };
        report_fix(
            pending,
            call.fun.pos().0 as u32,
            "preferFprint",
            msg,
            call.pos().0 as u32,
            call.end().0 as u32,
            format!("fmt.{fprint}({w_t}, {args_t})"),
        );
    };
    // $w.Write([]byte(fmt.Sprint*(...)))
    if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
        if sel.sel.name == "Write"
            && code::is_method_val(pass, sel, "Write")
            && call.args.len() == 1
        {
            if let Some(inner_s) = is_byte_slice_conv(&call.args[0]) {
                if let Some((fprint, args)) = is_fmt_sprint_call(pass, inner_s) {
                    if implements_writer_arity(pass, &sel.x) {
                        // Report("fmt.Fprint*($w, $args) should be preferred to the $$").
                        emit(pending, &sel.x, fprint, args, true);
                        return;
                    }
                }
            }
        }
        // $w.WriteString(fmt.Sprint*(...))
        if sel.sel.name == "WriteString"
            && code::is_method_val(pass, sel, "WriteString")
            && call.args.len() == 1
        {
            if let Some((fprint, args)) = is_fmt_sprint_call(pass, &call.args[0]) {
                if implements_string_writer_arity(pass, &sel.x)
                    && implements_writer_arity(pass, &sel.x)
                {
                    // Suggest-only rule: `suggestion: fmt.Fprint*($w, $args)`.
                    emit(pending, &sel.x, fprint, args, false);
                    return;
                }
            }
        }
    }

    // io.WriteString($w, fmt.Sprint*(...)): `io.WriteString` is a
    // package-resolved callee, so the import path is exactly `io`.
    if !is_bare_pkg_selector_call(call) || name.get(pass) != Some("io.WriteString") || call.args.len() != 2 {
        return;
    }
    let Some((fprint, args)) = is_fmt_sprint_call(pass, &call.args[1]) else {
        return;
    };
    // Suggest-only rule: `suggestion: fmt.Fprint*($w, $args)`.
    emit(pending, &call.args[0], fprint, args, false);
}

/// `preferStringWriter` overlaps `preferFprint` on `Write([]byte(fmt.Sprint*))`
/// and `io.WriteString(w, fmt.Sprint*)`: upstream runs both checkers and emits
/// both warnings. Which one the user ends up seeing is decided later, by
/// `issues.uniq-by-line` keeping the first finding on the line — and only when
/// that option is on. Suppressing here instead would drop the finding outright
/// under `uniq-by-line: false`.
fn check_prefer_string_writer(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    // $w.Write([]byte($s)) where $w implements StringWriter
    if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
        if sel.sel.name == "Write"
            && code::is_method_val(pass, sel, "Write")
            && call.args.len() == 1
        {
            if let Some(s) = is_byte_slice_conv(&call.args[0]) {
                if implements_string_writer_arity(pass, &sel.x) {
                    report_prefer_string_writer(pass, call, &sel.x, s, pending);
                    return;
                }
            }
        }
    }

    // io.WriteString($w, $s) where $w implements StringWriter
    if !is_bare_pkg_selector_call(call) || name.get(pass) != Some("io.WriteString") || call.args.len() != 2 {
        return;
    }
    if !implements_string_writer_arity(pass, &call.args[0]) {
        return;
    }
    report_prefer_string_writer(pass, call, &call.args[0], &call.args[1], pending);
}

/// `Suggest("$w.WriteString($s)").Report("$w.WriteString($s) should be
/// preferred to the $$")`, captures as ruleguard renders them.
fn report_prefer_string_writer(pass: &Pass<'_>, call: &CallExpr, w: &Expr, s: &Expr, pending: &mut Pending) {
    let (Some(w_t), Some(s_t)) = (ruleguard_capture(pass, w, true), ruleguard_capture(pass, s, false)) else {
        return;
    };
    let whole = call_text(pass, call).unwrap_or_default();
    let t = ruleguard_truncate;
    report_fix(
        pending,
        call.fun.pos().0 as u32,
        "preferStringWriter",
        format!("{}.WriteString({}) should be preferred to the {}", t(&w_t), t(&s_t), t(&whole)),
        call.pos().0 as u32,
        call.end().0 as u32,
        format!("{w_t}.WriteString({s_t})"),
    );
}

fn type_is_sync_map_ptr(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let s = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    );
    s == "*sync.Map" || (s.starts_with('*') && s.ends_with("/sync.Map"))
}

fn type_is_sync_wait_group(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let s = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    );
    // `Where(m["wg"].Type.Is("sync.WaitGroup"))` is an exact type match: a
    // `*sync.WaitGroup` receiver does not match, and upstream really does skip
    // it (the overwhelmingly common spelling).
    s == "sync.WaitGroup" || s.ends_with("/sync.WaitGroup")
}

fn type_is_bytes_buffer(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let s = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    );
    // Exact match, as with [`type_is_sync_wait_group`]: upstream's
    // `Where(m["buf"].Type.Is("bytes.Buffer"))` does not match `*bytes.Buffer`.
    s == "bytes.Buffer" || s.ends_with("/bytes.Buffer")
}

fn is_sync_map_method_call<'a>(
    pass: &Pass<'_>,
    call: &'a CallExpr,
    method: &str,
) -> Option<&'a Expr> {
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return None;
    };
    if sel.sel.name != method || call.args.len() != 1 {
        return None;
    }
    if !type_is_sync_map_ptr(pass, &sel.x) {
        return None;
    }
    Some(&sel.x)
}

fn check_sync_map_load_and_delete(
    pass: &Pass<'_>,
    stmts: &[Stmt],
    pending: &mut Pending,
) {
    for window in stmts.windows(2) {
        let (Stmt::AssignStmt(asgn), Stmt::IfStmt(ifs)) = (&window[0], &window[1]) else {
            continue;
        };
        if asgn.tok != Some(Token::DEFINE) || asgn.lhs.len() != 2 || asgn.rhs.len() != 1 {
            continue;
        }
        if ifs.init.is_some() || ifs.else_.is_some() {
            continue;
        }
        let Expr::Ident(_ok_id) = &ifs.cond else {
            continue;
        };
        if !exprs_equal(&asgn.lhs[1], &ifs.cond) {
            continue;
        }
        let Expr::CallExpr(load) = &asgn.rhs[0] else {
            continue;
        };
        let Some(m) = is_sync_map_method_call(pass, load, "Load") else {
            continue;
        };
        if ifs.body.list.is_empty() {
            continue;
        }
        let Stmt::ExprStmt(first) = &ifs.body.list[0] else {
            continue;
        };
        let Expr::CallExpr(del) = &first.x else {
            continue;
        };
        let Some(m2) = is_sync_map_method_call(pass, del, "Delete") else {
            continue;
        };
        if !exprs_equal(m, m2) || !exprs_equal(&load.args[0], &del.args[0]) {
            continue;
        }
        // `$m.LoadAndDelete`: as written, `&m` loses its `&` before the `.`.
        let m_t = ruleguard_capture(pass, m, true)
            .map(|t| ruleguard_truncate(&t))
            .unwrap_or_else(|| "m".into());
        report(
            pending,
            assign_pos(asgn),
            "syncMapLoadAndDelete",
            format!("use {m_t}.LoadAndDelete to perform load+delete operations atomically"),
        );
    }
}

fn check_dynamic_fmt_string(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "fmt.Errorf" && !name.ends_with("/fmt.Errorf") {
        return;
    }
    if call.args.len() != 1 {
        return;
    }
    let arg = &call.args[0];
    // fmt.Errorf($f($*args))
    if let Expr::CallExpr(inner) = arg {
        // Report(`use errors.New($f($*args)) or fmt.Errorf("%s", $f($*args)) instead`)
        // — `$f($*args)` is the whole inner call, argument list included.
        let (inner_m, inner_t) =
            rule_pair(pass, &Expr::CallExpr(inner.clone())).unwrap_or_else(|| ("f()".into(), "f()".into()));
        report_fix(
            pending,
            call.fun.pos().0 as u32,
            "dynamicFmtString",
            format!("use errors.New({inner_m}) or fmt.Errorf(\"%s\", {inner_m}) instead"),
            call.pos().0 as u32,
            call.end().0 as u32,
            // The message offers two ways out; `Suggest` names only the first.
            format!("errors.New({inner_t})"),
        );
        return;
    }
    // fmt.Errorf($f) where !$f.Const
    if is_const_expr(pass, arg) {
        return;
    }
    let (f_m, f_t) = rule_pair(pass, arg).unwrap_or_else(|| ("f".into(), "f".into()));
    report_fix(
        pending,
        call.fun.pos().0 as u32,
        "dynamicFmtString",
        format!("use errors.New({f_m}) or fmt.Errorf(\"%s\", {f_m}) instead"),
        call.pos().0 as u32,
        call.end().0 as u32,
        format!("errors.New({f_t})"),
    );
}

fn is_string_slice_composite(expr: &Expr) -> Option<&[Expr]> {
    let Expr::CompositeLit(lit) = expr else {
        return None;
    };
    let ty_ok = match lit.ty.as_deref() {
        Some(Expr::ArrayType(at)) if at.len.is_none() => {
            matches!(at.elt.as_ref(), Expr::Ident(id) if id.name == "string")
        }
        _ => false,
    };
    if !ty_ok {
        return None;
    }
    Some(&lit.elts)
}

fn check_string_concat_simplify(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "strings.Join" && !name.ends_with("/strings.Join") {
        return;
    }
    if call.args.len() != 2 {
        return;
    }
    let Some(elts) = is_string_slice_composite(&call.args[0]) else {
        return;
    };
    let glue = &call.args[1];
    // The pattern's `""` is a literal compared by value: `` `` `` is it too.
    let empty_glue = matches!(glue, Expr::BasicLit(lit)
        if lit.kind == Some(Token::STRING) && unquote_basic_string(&lit.value).as_deref() == Some(""));
    // `Suggest`-only arms: the message is `suggestion: ` plus the template
    // with each capture as written and cut to `<...>`; the fix is not cut.
    let parts: Vec<&Expr> = match elts {
        [x, y] if empty_glue => vec![x, y],
        [x, y, z] if empty_glue => vec![x, y, z],
        [x, y] => vec![x, glue, y],
        _ => return,
    };
    let Some(pairs) = parts.iter().map(|e| rule_pair(pass, e)).collect::<Option<Vec<_>>>() else {
        return;
    };
    let (msg, fix): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
    report_fix(
        pending,
        call.fun.pos().0 as u32,
        "stringConcatSimplify",
        format!("suggestion: {}", msg.join(" + ")),
        call.pos().0 as u32,
        call.end().0 as u32,
        fix.join(" + "),
    );
}

fn is_sync_once_func_call(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let Some(name) = code::call_name(pass, &call.fun).or_else(|| call_qualified_name(call)) else {
        return false;
    };
    (name == "sync.OnceFunc" || name.ends_with("/sync.OnceFunc")) && call.args.len() == 1
}

fn check_bad_sync_once_func_call(
    pass: &Pass<'_>,
    call: &CallExpr,
    pending: &mut Pending,
) {
    // sync.OnceFunc($x)()
    let Expr::CallExpr(inner) = call.fun.as_ref() else {
        return;
    };
    if !is_sync_once_func_call(pass, inner) {
        return;
    }
    let x_t = rule_msg(pass, &inner.args[0]).unwrap_or_else(|| "f".into());
    report(
        pending,
        call.fun.pos().0 as u32,
        "badSyncOnceFunc",
        format!(
            "possible sync.OnceFunc misuse, consider to assign sync.OnceFunc({x_t}) to a variable"
        ),
    );
}

fn check_bad_sync_once_func_stmts(
    pass: &Pass<'_>,
    stmts: &[Stmt],
    pending: &mut Pending,
) {
    for s in stmts {
        let Stmt::ExprStmt(e) = s else {
            continue;
        };
        let Expr::CallExpr(call) = &e.x else {
            continue;
        };
        // Immediate call is handled separately; skip here.
        if matches!(call.fun.as_ref(), Expr::CallExpr(_)) {
            continue;
        }
        if !is_sync_once_func_call(pass, call) {
            continue;
        }
        let x_t = rule_msg(pass, &call.args[0]).unwrap_or_else(|| "f".into());
        report(
            pending,
            call.fun.pos().0 as u32,
            "badSyncOnceFunc",
            format!("possible sync.OnceFunc misuse, sync.OnceFunc({x_t}) result is not used"),
        );
    }
}

fn case_fold_call_arg<'a>(pass: &Pass<'_>, expr: &'a Expr, want: &str) -> Option<&'a Expr> {
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    let name = code::call_name(pass, &call.fun).or_else(|| call_qualified_name(call))?;
    if (name == want || name.ends_with(&format!("/{want}"))) && call.args.len() == 1 {
        Some(&call.args[0])
    } else {
        None
    }
}

fn check_equal_fold_strings(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    if bin.op != Token::EQL && bin.op != Token::NEQ {
        return;
    }
    let left_lower = case_fold_call_arg(pass, &bin.x, "strings.ToLower");
    let left_upper = case_fold_call_arg(pass, &bin.x, "strings.ToUpper");
    let right_lower = case_fold_call_arg(pass, &bin.y, "strings.ToLower");
    let right_upper = case_fold_call_arg(pass, &bin.y, "strings.ToUpper");

    let (x, y) = match (
        left_lower.is_some() || left_upper.is_some(),
        right_lower.is_some() || right_upper.is_some(),
    ) {
        (true, true) => {
            // Both sides folded: require same case transform (ToLower/ToLower or ToUpper/ToUpper).
            let left_is_lower = left_lower.is_some();
            let right_is_lower = right_lower.is_some();
            if left_is_lower != right_is_lower {
                return;
            }
            (
                left_lower.or(left_upper).unwrap(),
                right_lower.or(right_upper).unwrap(),
            )
        }
        // gogrep does not look through parentheses: `$y` is `("abc")` as
        // written, and `(strings.ToLower(s)) == t` is no match at all.
        (true, false) => (left_lower.or(left_upper).unwrap(), bin.y.as_ref()),
        (false, true) => (bin.x.as_ref(), right_lower.or(right_upper).unwrap()),
        (false, false) => return,
    };

    // `.Where(m["x"].Pure && m["y"].Pure)`: ruleguard's `isPure` accepts a type
    // conversion, and dapr compares `strings.ToLower(string(v.Protocol))` with
    // `string(protocol)`. It does **not** accept a type assertion, so
    // `strings.ToLower(v.(string)) == t` is not a finding.
    if !is_pure(pass, x) || !is_pure(pass, y) {
        return;
    }
    // `m["x"].Text != m["y"].Text` compares the source; the message cuts each
    // capture to `<...>`, the fix does not.
    let (Some((xm, xt)), Some((ym, yt))) = (rule_pair(pass, x), rule_pair(pass, y)) else {
        return;
    };
    if xt == yt {
        return;
    }
    let bang = if bin.op == Token::NEQ { "!" } else { "" };
    let suggest = format!("{bang}strings.EqualFold({xt}, {yt})");
    report_fix(
        pending,
        bin.x.pos().0 as u32,
        "equalFold",
        format!("consider replacing with {bang}strings.EqualFold({xm}, {ym})"),
        bin.x.pos().0 as u32,
        bin.y.end().0 as u32,
        suggest,
    );
}

fn check_equal_fold_bytes(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "bytes.Equal" && !name.ends_with("/bytes.Equal") {
        return;
    }
    if call.args.len() != 2 {
        return;
    }
    let a = &call.args[0];
    let b = &call.args[1];
    let a_lower = case_fold_call_arg(pass, a, "bytes.ToLower");
    let a_upper = case_fold_call_arg(pass, a, "bytes.ToUpper");
    let b_lower = case_fold_call_arg(pass, b, "bytes.ToLower");
    let b_upper = case_fold_call_arg(pass, b, "bytes.ToUpper");

    let (x, y) = match (
        a_lower.is_some() || a_upper.is_some(),
        b_lower.is_some() || b_upper.is_some(),
    ) {
        (true, true) => {
            let a_is_lower = a_lower.is_some();
            let b_is_lower = b_lower.is_some();
            if a_is_lower != b_is_lower {
                return;
            }
            (a_lower.or(a_upper).unwrap(), b_lower.or(b_upper).unwrap())
        }
        (true, false) => (a_lower.or(a_upper).unwrap(), b),
        (false, true) => (a, b_lower.or(b_upper).unwrap()),
        (false, false) => return,
    };

    // The same `Where` as the strings rules: ruleguard's `isPure`, which
    // accepts a conversion (`[]byte(t)`), and a source-text inequality.
    if !is_pure(pass, x) || !is_pure(pass, y) {
        return;
    }
    let (Some((xm, xt)), Some((ym, yt))) = (rule_pair(pass, x), rule_pair(pass, y)) else {
        return;
    };
    if xt == yt {
        return;
    }
    report_fix(
        pending,
        call.fun.pos().0 as u32,
        "equalFold",
        format!("consider replacing with bytes.EqualFold({xm}, {ym})"),
        call.pos().0 as u32,
        call.end().0 as u32,
        format!("bytes.EqualFold({xt}, {yt})"),
    );
}

fn check_sprintf_quoted_string(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    if name != "fmt.Sprintf" && !name.ends_with("/fmt.Sprintf") {
        return;
    }
    if call.args.is_empty() {
        return;
    }
    let Expr::BasicLit(lit) = &call.args[0] else {
        return;
    };
    let v = lit.value.as_str();
    if v.len() < 2 {
        return;
    }
    // Constant patterns, but this runs per `fmt.Sprintf` call site — compiling
    // them here made the `regex` compiler show up in the profile
    // (PERF_TASKS_V3 V1-8).
    static QUOTED_PCT_S: OnceLock<Regex> = OnceLock::new();
    static ESCAPED_PCT_S: OnceLock<Regex> = OnceLock::new();
    let quoted_pct_s =
        QUOTED_PCT_S.get_or_init(|| Regex::new(r#"^`.*"%s".*`$"#).expect("quoted %s regex"));
    let escaped_pct_s =
        ESCAPED_PCT_S.get_or_init(|| Regex::new(r#"^".*\\"%s\\".*"$"#).expect("escaped %s regex"));
    // go-critic v0.15.0 (golangci-lint 2.14.0) adds a second rule for a
    // double-quoted format holding a backquoted `%s` ("`%s`"). Through
    // v0.14.x the rulesdata carried one rule for the pattern, and
    // `fmt.Sprintf("foo `+"`%s`"+` bar", s)` reported nothing (golangci-lint
    // 2.12); v0.15.0's rulesdata carries both. The texts cannot match both.
    static BACKQUOTED_PCT_S: OnceLock<Regex> = OnceLock::new();
    let backquoted_pct_s = BACKQUOTED_PCT_S
        .get_or_init(|| Regex::new(r#"^".*`%s`.*"$"#).expect("backquoted %s regex"));
    if quoted_pct_s.is_match(v) || escaped_pct_s.is_match(v) {
        report(
            pending,
            call.fun.pos().0 as u32,
            "sprintfQuotedString",
            r#"use %q instead of "%s" for quoted strings"#,
        );
    } else if backquoted_pct_s.is_match(v) {
        report(
            pending,
            call.fun.pos().0 as u32,
            "sprintfQuotedString",
            r#"use %#q instead of "`%s`" for backquoted strings"#,
        );
    }
}

fn type_is_time(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut typ = unalias_readonly(&artifacts.types, typ);
    if let TypeData::Pointer(p) = artifacts.types.get(typ) {
        typ = unalias_readonly(&artifacts.types, p.elem());
    }
    let s = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    );
    s == "time.Time" || s.ends_with("/time.Time")
}

fn method_recv_named<'a>(pass: &Pass<'_>, expr: &'a Expr, method: &str) -> Option<&'a Expr> {
    let Expr::CallExpr(call) = unparen(expr) else {
        return None;
    };
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return None;
    };
    if sel.sel.name != method || !call.args.is_empty() {
        return None;
    }
    // Prefer typed method when available; fall back to selector name.
    if code::is_method_val(pass, sel, method) || type_of(pass, &sel.x).is_some() {
        Some(&sel.x)
    } else {
        None
    }
}

/// The Go version go-critic's version-gated checks see.
///
/// golangci-lint calls `linterCtx.SetGoVersion(settings.Go)` with `run.go`, so
/// the configured version wins over the module's own go directive. With no
/// `run.go` the loader detects the module version and sets the same thing, so
/// falling back to it here is the same answer.
fn gocritic_go_version(pass: &Pass<'_>) -> String {
    pass.settings::<GocriticOptions>("gocritic")
        .and_then(|o| o.go.clone())
        .map(|v| {
            if v.starts_with("go") {
                v
            } else {
                format!("go{v}")
            }
        })
        .filter(|v| v != "go")
        .unwrap_or_else(|| code::module_go_version(pass))
}

fn check_time_expr_simplify(pass: &Pass<'_>, bin: &BinaryExpr, pending: &mut Pending) {
    if code::version_compare(&gocritic_go_version(pass), "go1.17") < 0 {
        return;
    }
    if !gogrep_int_lit(&bin.y, 1000) {
        return;
    }
    // `$$` and `$t` as written, cut to `<...>` in the message only.
    let Some(whole) = rule_msg(pass, &Expr::BinaryExpr(bin.clone())) else {
        return;
    };
    if bin.op == Token::QUO {
        if let Some(recv) = method_recv_named(pass, &bin.x, "Unix") {
            if type_is_time(pass, recv) {
                let (tm, t) = rule_pair(pass, recv).unwrap_or_else(|| ("t".into(), "t".into()));
                report_fix(
                    pending,
                    bin.x.pos().0 as u32,
                    "timeExprSimplify",
                    format!("use {tm}.UnixMilli() instead of {whole}"),
                    bin.x.pos().0 as u32,
                    bin.y.end().0 as u32,
                    format!("{t}.UnixMilli()"),
                );
            }
        }
    } else if bin.op == Token::MUL {
        if let Some(recv) = method_recv_named(pass, &bin.x, "UnixNano") {
            if type_is_time(pass, recv) {
                let (tm, t) = rule_pair(pass, recv).unwrap_or_else(|| ("t".into(), "t".into()));
                report_fix(
                    pending,
                    bin.x.pos().0 as u32,
                    "timeExprSimplify",
                    format!("use {tm}.UnixMicro() instead of {whole}"),
                    bin.x.pos().0 as u32,
                    bin.y.end().0 as u32,
                    format!("{t}.UnixMicro()"),
                );
            }
        }
    }
}

fn match_append_assign<'a>(stmt: &'a Stmt, slice: Option<&Expr>) -> Option<&'a CallExpr> {
    let Stmt::AssignStmt(assign) = stmt else {
        return None;
    };
    if assign.lhs.len() != 1 || assign.rhs.len() != 1 {
        return None;
    }
    let Expr::CallExpr(call) = &assign.rhs[0] else {
        return None;
    };
    let Expr::Ident(fun) = call.fun.as_ref() else {
        return None;
    };
    if fun.name != "append" || call.ellipsis.is_valid() {
        return None;
    }
    if call.args.is_empty() || !exprs_equal(&assign.lhs[0], &call.args[0]) {
        return None;
    }
    if let Some(prev) = slice {
        if !exprs_equal(prev, &call.args[0]) {
            return None;
        }
    }
    Some(call)
}

fn check_append_combine(stmts: &[Stmt], pending: &mut Pending) {
    let mut cause_pos: Option<u32> = None;
    let mut slice: Option<&Expr> = None;
    let mut chain = 0usize;

    let flush = |cause_pos: &mut Option<u32>,
                 slice: &mut Option<&Expr>,
                 chain: &mut usize,
                 pending: &mut Pending| {
        if *chain > 1 {
            if let Some(pos) = *cause_pos {
                report(
                    pending,
                    pos,
                    "appendCombine",
                    format!("can combine chain of {chain} appends into one"),
                );
            }
        }
        *chain = 0;
        *slice = None;
        *cause_pos = None;
    };

    for stmt in stmts {
        match match_append_assign(stmt, slice) {
            Some(call) => {
                if chain == 0 {
                    chain = 1;
                    slice = Some(&call.args[0]);
                    cause_pos = Some(stmt.pos().0 as u32);
                } else {
                    chain += 1;
                }
            }
            None => flush(&mut cause_pos, &mut slice, &mut chain, pending),
        }
    }
    flush(&mut cause_pos, &mut slice, &mut chain, pending);
}

fn is_trivial_return(pass: &Pass<'_>, ret: &ReturnStmt) -> bool {
    ret.results.iter().all(|e| is_const_expr(pass, e))
}

/// The deferred call through `astfmt.Sprint`, which prints with an **empty**
/// `FileSet`: every position is on the same line, so the source's line breaks
/// go, and comments pile up after the node.
fn defer_stmt_summary(nodes: &CommentedNodes<'_, '_>, d: &DeferStmt) -> Option<String> {
    let render = |d: &DeferStmt| {
        let fset = Arc::new(FileSet::new());
        if let Expr::FuncLit(fl) = d.call.fun.as_ref() {
            let ty = Expr::FuncType(Box::new(fl.ty.clone()));
            let ty = print_node(&fset, PrintNode::Expr(&ty))?;
            Some(format!("defer {ty}{{...}}(...)"))
        } else {
            print_node(&fset, PrintNode::Stmt(&Stmt::DeferStmt(d.clone())))
        }
    };
    let stmt_pos = d.defer_;
    match nodes.twin(
        stmt_pos,
        d.call.end(),
        |n| match n {
            NodeRef::DeferStmt(d) => Some((d.defer_, d.call.end())),
            _ => None,
        },
        |n| match n {
            NodeRef::DeferStmt(d) => Some(d.clone()),
            _ => None,
        },
    ) {
        Some((_, d)) => render(&d),
        None => render(d),
    }
}

fn check_defer_before_return(
    nodes: &CommentedNodes<'_, '_>,
    body: &BlockStmt,
    is_func: bool,
    pending: &mut Pending,
) {
    let mut explicit_return = false;
    let mut ret_index = body.list.len();
    for (i, stmt) in body.list.iter().enumerate() {
        let Stmt::ReturnStmt(ret) = stmt else {
            continue;
        };
        explicit_return = true;
        if !is_trivial_return(nodes.pass, ret) {
            continue;
        }
        ret_index = i;
        break;
    }
    if ret_index == 0 {
        return;
    }
    let Some(Stmt::DeferStmt(d)) = body.list.get(ret_index - 1) else {
        return;
    };
    if is_func || explicit_return {
        let Some(summary) = defer_stmt_summary(nodes, d) else {
            return;
        };
        report(
            pending,
            d.defer_.0 as u32,
            "unnecessaryDefer",
            format!("{summary} is placed just before return"),
        );
    }
}

/// `unnecessaryDeferChecker.Visit`: `isFunc` is what the last visited node left
/// behind. Every node that is not a block clears it — and so does leaving any
/// node — so it survives only into the function's body and a block that opens
/// that body. A literal sets it, but `ast.Walk` visits its type before its body.
fn check_unnecessary_defer_func(
    nodes: &CommentedNodes<'_, '_>,
    f: &FuncDecl,
    pending: &mut Pending,
) {
    let Some(body) = &f.body else {
        return;
    };
    let mut is_func = true;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if let Some(NodeRef::BlockStmt(b)) = n {
            check_defer_before_return(nodes, b, is_func, pending);
        } else {
            is_func = false;
        }
        true
    });
}

fn has_string_method(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    // DEFERRED: true fmt.Stringer Implements; method-name + arity heuristic.
    method_result_count(pass, typ, "String") == Some(1)
}

fn type_is_reflect_value(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(typ) = type_of(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let s = type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        unalias_readonly(&artifacts.types, typ),
        None,
    );
    s == "reflect.Value" || s.ends_with("/reflect.Value")
}

fn check_redundant_sprint(pass: &Pass<'_>, call: &CallExpr, name: &CallName<'_>, pending: &mut Pending) {
    let Some(name) = name.get(pass) else {
        return;
    };
    let arg = if name == "fmt.Sprint" || name.ends_with("/fmt.Sprint") {
        if call.args.len() != 1 {
            return;
        }
        &call.args[0]
    } else if name == "fmt.Sprintf" || name.ends_with("/fmt.Sprintf") {
        if call.args.len() != 2 {
            return;
        }
        let Expr::BasicLit(lit) = &call.args[0] else {
            return;
        };
        // gogrep compares a string literal by its unquoted value, so the
        // pattern's `"%s"` matches `` `%s` `` too.
        if !matches!(unquote_basic_string(&lit.value).as_deref(), Some("%s" | "%v")) {
            return;
        }
        &call.args[1]
    } else {
        return;
    };

    if type_is_reflect_value(pass, arg) {
        return;
    }
    // `$x` as written; the message cuts it to `<...>`, the fix does not.
    let Some((arg_m, arg_t)) = rule_pair(pass, arg) else {
        return;
    };
    if is_string_typed(pass, arg) {
        report_fix(
            pending,
            call.fun.pos().0 as u32,
            "redundantSprint",
            format!("{arg_m} is already string"),
            call.pos().0 as u32,
            call.end().0 as u32,
            arg_t.clone(),
        );
        return;
    }
    if has_string_method(pass, arg) {
        // `$x.String()`: `fixedText` drops the `&` of `&v` before the `.`, in
        // the message and in the fix alike.
        let Some(arg_t) = ruleguard_capture(pass, arg, true) else {
            return;
        };
        let arg_m = ruleguard_truncate(&arg_t);
        report_fix(
            pending,
            call.fun.pos().0 as u32,
            "redundantSprint",
            format!("use {arg_m}.String() instead"),
            call.pos().0 as u32,
            call.end().0 as u32,
            format!("{arg_t}.String()"),
        );
    }
}

// --- batch 13: typeUnparen / importShadow / unnamedResult / whyNoLint /
// hugeParam / rangeValCopy -------------------------------------------------

/// `goStdlib` (go-critic v0.15.0 checkers/utils.go): the `go list std`
/// output upstream checked in, without `internal` and `vendor` packages.
/// Vendored rather than derived — a module path with no dot (`myapp/db`) is
/// not stdlib to go-critic, and neither is a std package newer than the list.
const GO_STDLIB: &[&str] = &[
    "archive/tar", "archive/zip", "bufio", "bytes", "cmp", "compress/bzip2", "compress/flate",
    "compress/gzip", "compress/lzw", "compress/zlib", "container/heap", "container/list",
    "container/ring", "context", "crypto", "crypto/aes", "crypto/cipher", "crypto/des",
    "crypto/dsa", "crypto/ecdh", "crypto/ecdsa", "crypto/ed25519", "crypto/elliptic",
    "crypto/fips140", "crypto/hkdf", "crypto/hmac", "crypto/hpke", "crypto/md5", "crypto/mldsa",
    "crypto/mlkem", "crypto/mlkem/mlkemtest", "crypto/pbkdf2", "crypto/rand", "crypto/rc4",
    "crypto/rsa", "crypto/sha1", "crypto/sha256", "crypto/sha3", "crypto/sha512",
    "crypto/subtle", "crypto/tls", "crypto/x509", "crypto/x509/pkix", "database/sql",
    "database/sql/driver", "debug/buildinfo", "debug/dwarf", "debug/elf", "debug/gosym",
    "debug/macho", "debug/pe", "debug/plan9obj", "embed", "encoding", "encoding/ascii85",
    "encoding/asn1", "encoding/base32", "encoding/base64", "encoding/binary", "encoding/csv",
    "encoding/gob", "encoding/hex", "encoding/json", "encoding/json/jsontext",
    "encoding/json/v2", "encoding/pem", "encoding/xml", "errors", "expvar", "flag", "fmt",
    "go/ast", "go/build", "go/build/constraint", "go/constant", "go/doc", "go/doc/comment",
    "go/format", "go/importer", "go/parser", "go/printer", "go/scanner", "go/token", "go/types",
    "go/version", "hash", "hash/adler32", "hash/crc32", "hash/crc64", "hash/fnv",
    "hash/maphash", "html", "html/template", "image", "image/color", "image/color/palette",
    "image/draw", "image/gif", "image/jpeg", "image/png", "index/suffixarray", "io", "io/fs",
    "io/ioutil", "iter", "log", "log/internal", "log/slog", "log/slog/internal", "log/syslog",
    "maps", "math", "math/big", "math/bits", "math/cmplx", "math/rand", "math/rand/v2", "mime",
    "mime/multipart", "mime/quotedprintable", "net", "net/http", "net/http/cgi",
    "net/http/cookiejar", "net/http/fcgi", "net/http/httptest", "net/http/httptrace",
    "net/http/httputil", "net/http/internal", "net/http/pprof", "net/mail", "net/netip",
    "net/rpc", "net/rpc/jsonrpc", "net/smtp", "net/textproto", "net/url", "os", "os/exec",
    "os/signal", "os/user", "path", "path/filepath", "plugin", "reflect", "regexp",
    "regexp/syntax", "runtime", "runtime/cgo", "runtime/coverage", "runtime/debug",
    "runtime/metrics", "runtime/pprof", "runtime/race", "runtime/trace", "slices", "sort",
    "strconv", "strings", "structs", "sync", "sync/atomic", "syscall", "testing",
    "testing/cryptotest", "testing/fstest", "testing/iotest", "testing/quick",
    "testing/slogtest", "testing/synctest", "text/scanner", "text/tabwriter", "text/template",
    "text/template/parse", "time", "time/tzdata", "unicode", "unicode/utf16", "unicode/utf8",
    "unique", "unsafe", "uuid", "weak",
];

/// `isStdlibPkg`: `goStdlib[pkg.Path()]`.
fn is_stdlib_pkg_path(path: &str) -> bool {
    GO_STDLIB.binary_search(&path).is_ok()
}

/// The import literal decoded as go/types does; a literal it rejects keeps
/// its quotes trimmed (it imports nothing, so the name cannot match anyway).
fn decoded_import_path(imp: &ImportSpec) -> String {
    guff_types::resolver::validated_import_path(&imp.path.value)
        .unwrap_or_else(|_| imp.path.value.trim_matches(|c| c == '"' || c == '`').to_string())
}

/// Syntax-only fallback for [`collect_import_names`]: the local name is the
/// renaming, else the last path element.
fn import_local_name(imp: &ImportSpec) -> Option<(String, String)> {
    let path = decoded_import_path(imp);
    if path == "C" {
        return None;
    }
    let name = if let Some(n) = &imp.name {
        if n.name == "." || n.name == "_" {
            return None;
        }
        n.name.clone()
    } else {
        path.rsplit('/').next().unwrap_or(&path).to_string()
    };
    Some((name, path))
}

/// `resolvePkgObjects`: each import's `PkgName` — `ObjectOf(spec.Name)` for a
/// renaming, else `Implicits[spec]`, named `obj.Name()` (the imported
/// package's own name: `gopkg.in/yaml.v3` is `yaml`) — mapped to
/// `pkg.Path()` for the message. Without type information, falls back to the
/// syntax.
fn collect_import_names(pass: &Pass<'_>, file: &File) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let typed = pass.types_info().zip(pass.pkg().type_artifacts.as_ref());
    for imp in &file.imports {
        if let Some((info, artifacts)) = typed {
            let obj = match &imp.name {
                Some(n) => info.defs.get(&n.id).and_then(|o| *o),
                None => info.implicits.get(&imp.id).copied(),
            };
            if let Some(obj) = obj {
                if let ObjectData::PkgName(pn) = artifacts.objects.get(obj) {
                    if decoded_import_path(imp) == "C" {
                        continue;
                    }
                    let name = match &imp.name {
                        Some(n) => n.name.clone(),
                        None => obj.name(&artifacts.objects).to_string(),
                    };
                    if name == "." || name == "_" {
                        continue;
                    }
                    let path = artifacts.packages.get(pn.imported()).path().to_string();
                    out.insert(name, path);
                    continue;
                }
            }
        }
        if let Some((name, path)) = import_local_name(imp) {
            out.insert(name, path);
        }
    }
    out
}

fn warn_import_shadow(
    id: &Ident,
    imports: &HashMap<String, String>,
    pending: &mut Pending,
) {
    if id.name == "_" {
        return;
    }
    let Some(path) = imports.get(&id.name) else {
        return;
    };
    if is_stdlib_pkg_path(path) {
        report(
            pending,
            id.pos().0 as u32,
            "importShadow",
            format!("shadow of imported package '{}'", id.name),
        );
    } else {
        report(
            pending,
            id.pos().0 as u32,
            "importShadow",
            format!("shadow of imported from '{}' package '{}'", path, id.name),
        );
    }
}

fn check_import_shadow_fields(
    fields: Option<&FieldList>,
    imports: &HashMap<String, String>,
    pending: &mut Pending,
) {
    let Some(fl) = fields else {
        return;
    };
    for f in &fl.list {
        for name in &f.names {
            warn_import_shadow(name, imports, pending);
        }
    }
}

fn check_import_shadow_func(
    pass: &Pass<'_>,
    f: &FuncDecl,
    imports: &HashMap<String, String>,
    pending: &mut Pending,
) {
    // `astwalk.walkSignature` order: params, results, then the receiver.
    // Results were missing entirely, so a named result shadowing an import
    // went unreported (upstream flags `func C() (os int)`).
    let Some(body) = &f.body else {
        return;
    };
    check_import_shadow_fields(f.ty.params.as_ref(), imports, pending);
    check_import_shadow_fields(f.ty.results.as_ref(), imports, pending);
    check_import_shadow_fields(f.recv.as_ref(), imports, pending);
    // Mirrors `astwalk.localDefWalker.walkFuncBody`, whose two cases both end
    // in `return false`. What it does *not* visit is as load-bearing as what
    // it does — all three of these are unreported upstream, measured against
    // golangci-lint 2.12.2:
    //
    //   for os, strings := range m {}   // a RangeStmt is not an AssignStmt
    //   f = func() { os := 1 }          // non-define assign: not descended
    //   var g = func() { os := 1 }      // GenDecl: not descended
    //
    // while a closure reached any other way (`func() { os := 1 }()`) is.
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::AssignStmt(a) => {
                if a.tok == Some(Token::DEFINE) {
                    for lhs in &a.lhs {
                        if let Expr::Ident(id) = lhs {
                            if is_def_ident(pass, id) {
                                warn_import_shadow(id, imports, pending);
                            }
                        }
                    }
                }
                // `return false` for *either* token: upstream stops here even
                // when the assignment defines nothing.
                false
            }
            NodeRef::ValueSpec(vs) => {
                for name in &vs.names {
                    warn_import_shadow(name, imports, pending);
                }
                false
            }
            _ => true,
        }
    });
}

/// `typep.IsTypeExpr`: decided by syntax, with identifiers resolved to a type
/// name. An instantiated generic type (`T[int]`) is *not* one.
fn is_type_expr_syntax(pass: &Pass<'_>, e: &Expr) -> bool {
    match e {
        Expr::StarExpr(s) => is_type_expr_syntax(pass, &s.x),
        Expr::ParenExpr(p) => is_type_expr_syntax(pass, &p.x),
        Expr::SelectorExpr(s) => is_type_name(pass, &s.sel),
        Expr::Ident(id) => is_type_name(pass, id),
        Expr::FuncType(_)
        | Expr::StructType(_)
        | Expr::InterfaceType(_)
        | Expr::ArrayType(_)
        | Expr::MapType(_)
        | Expr::ChanType(_) => true,
        _ => false,
    }
}

fn is_type_name(pass: &Pass<'_>, id: &Ident) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    code::object_of(pass, id)
        .is_some_and(|o| matches!(artifacts.objects.get(o), ObjectData::TypeName(_)))
}

/// `astwalk.typeExprWalker` driving `typeUnparenChecker`.
struct TypeUnparen<'p, 'a> {
    nodes: &'p CommentedNodes<'p, 'a>,
    pending: &'p mut Pending,
}

impl TypeUnparen<'_, '_> {
    fn walk_file(&mut self) {
        let file = self.nodes.file;
        for decl in &file.decls {
            match decl {
                // The receiver and the type parameters are not walked, and
                // neither is a function without a body.
                Decl::FuncDecl(f) => {
                    if let Some(body) = &f.body {
                        self.walk_signature(&f.ty);
                        self.inspect(NodeRef::BlockStmt(body));
                    }
                }
                Decl::GenDecl(g) if g.tok != Some(Token::IMPORT) => {
                    self.inspect(NodeRef::GenDecl(g));
                }
                _ => {}
            }
        }
    }

    fn walk_signature(&mut self, ty: &FuncType) {
        for list in [&ty.params, &ty.results].into_iter().flatten() {
            for t in list.list.iter().filter_map(|f| f.ty.as_ref()) {
                self.inspect(walk::expr_ref(t));
            }
        }
    }

    fn inspect(&mut self, root: NodeRef<'_>) {
        walk::preorder_prune(root, |n| self.walk(n));
    }

    /// `typeExprWalker.walk`; the answer is whether to descend.
    fn walk(&mut self, n: NodeRef<'_>) -> bool {
        match n {
            NodeRef::ParenExpr(p) => {
                if !is_type_expr_syntax(self.nodes.pass, &p.x) {
                    return true;
                }
                let msg = match p.x.as_ref() {
                    Expr::StructType(_) => "could simplify (struct{...}) to struct{...}",
                    Expr::InterfaceType(_) => "could simplify (interface{...}) to interface{...}",
                    _ => {
                        self.check_type(n);
                        return false;
                    }
                };
                report(self.pending, p.lparen.0 as u32, "typeUnparen", msg);
                true
            }
            NodeRef::StarExpr(s) => {
                if !is_type_expr_syntax(self.nodes.pass, &s.x) {
                    return true;
                }
                self.check_type(n);
                false
            }
            NodeRef::ChanType(_)
            | NodeRef::MapType(_)
            | NodeRef::FuncType(_)
            | NodeRef::ArrayType(_) => {
                self.check_type(n);
                false
            }
            // `(*T)(x)`, `(func())(f)` and `(*T).M` need the outer parentheses.
            NodeRef::CallExpr(c) => self.inspect_inner(&c.fun),
            NodeRef::SelectorExpr(s) => self.inspect_inner(&s.x),
            NodeRef::InterfaceType(i) => {
                for t in i.methods.list.iter().filter_map(|f| f.ty.as_ref()) {
                    match t {
                        Expr::FuncType(ft) => self.walk_signature(ft),
                        // One `walk` call, not an `ast.Inspect`: a union's
                        // terms are never reached.
                        _ => {
                            self.walk(walk::expr_ref(t));
                        }
                    }
                }
                false
            }
            _ => true,
        }
    }

    /// When it answers `false` the rest of the node — a call's arguments — is
    /// not visited either.
    fn inspect_inner(&mut self, x: &Expr) -> bool {
        if let Expr::ParenExpr(p) = x {
            if matches!(p.x.as_ref(), Expr::StarExpr(_) | Expr::FuncType(_))
                && is_type_expr_syntax(self.nodes.pass, &p.x)
            {
                self.inspect(walk::expr_ref(&p.x));
                return false;
            }
        }
        true
    }

    fn check_type(&mut self, n: NodeRef<'_>) {
        if !has_redundant_parens(n) {
            return;
        }
        let Some(cause) = type_node_expr(n) else {
            return;
        };
        let (pos, end) = (cause.pos(), cause.end());
        let (fset, cause) = self
            .nodes
            .twin(pos, end, type_node_span, type_node_expr)
            .unwrap_or((self.nodes.pass.fset(), cause));
        let rendered = print_node(fset, PrintNode::Expr(&cause)).and_then(|before| {
            let after = remove_redundant_parens(cause);
            Some((before, print_node(fset, PrintNode::Expr(&after))?))
        });
        if let Some((before, after)) = rendered {
            report(
                self.pending,
                pos.0 as u32,
                "typeUnparen",
                format!("could simplify {before} to {after}"),
            );
        }
    }
}

/// The node kinds `typeUnparen` compares, as an owned expression.
fn type_node_expr(n: NodeRef<'_>) -> Option<Expr> {
    Some(match n {
        NodeRef::ParenExpr(x) => Expr::ParenExpr(x.clone()),
        NodeRef::StarExpr(x) => Expr::StarExpr(x.clone()),
        NodeRef::ArrayType(x) => Expr::ArrayType(x.clone()),
        NodeRef::MapType(x) => Expr::MapType(x.clone()),
        NodeRef::ChanType(x) => Expr::ChanType(x.clone()),
        NodeRef::FuncType(x) => Expr::FuncType(Box::new(x.clone())),
        _ => return None,
    })
}

/// The span of a node [`type_node_expr`] answers for, without the clone.
fn type_node_span(n: NodeRef<'_>) -> Option<(Pos, Pos)> {
    Some(match n {
        NodeRef::ParenExpr(x) => (x.lparen, Pos(x.rparen.0 + 1)),
        NodeRef::StarExpr(x) => (x.star, x.x.end()),
        NodeRef::ArrayType(x) => (x.lbrack, x.elt.end()),
        NodeRef::MapType(x) => (x.map_, x.value.end()),
        NodeRef::ChanType(x) => (x.begin, x.value.end()),
        NodeRef::FuncType(x) => (x.pos(), x.end()),
        _ => return None,
    })
}

/// `chan (<-chan T)` and the like: `removeRedundantParens` keeps parentheses
/// around a nested channel type unless both are bidirectional. Answers the
/// nested channel type inside them.
fn required_chan_parens(c: &ChanType) -> Option<&ChanType> {
    let Expr::ParenExpr(p) = c.value.as_ref() else {
        return None;
    };
    let Expr::ChanType(inner) = p.x.as_ref() else {
        return None;
    };
    let both = |d: ChanDir| d.0 == ChanDir::SEND.0 | ChanDir::RECV.0;
    (!both(inner.dir) || !both(c.dir)).then_some(inner)
}

/// Whether [`remove_redundant_parens`] would change `n` — upstream's
/// `!astequal.Expr(e, noParens)`, without building the copy first.
fn has_redundant_parens(n: NodeRef<'_>) -> bool {
    let sub = |e: &Expr| has_redundant_parens(walk::expr_ref(e));
    let list = |l: &Option<FieldList>| {
        l.iter()
            .flat_map(|l| &l.list)
            .filter_map(|f| f.ty.as_ref())
            .any(sub)
    };
    match n {
        NodeRef::ParenExpr(_) => true,
        NodeRef::ArrayType(a) => sub(&a.elt),
        NodeRef::StarExpr(s) => sub(&s.x),
        NodeRef::FuncType(f) => list(&f.params) || list(&f.results),
        NodeRef::MapType(m) => sub(&m.key) || sub(&m.value),
        NodeRef::ChanType(c) => match required_chan_parens(c) {
            Some(inner) => has_redundant_parens(NodeRef::ChanType(inner)),
            None => sub(&c.value),
        },
        _ => false,
    }
}

/// `typeUnparenChecker.removeRedundantParens`. It does not look inside array
/// lengths, `...T`, type arguments, or struct and interface bodies.
fn remove_redundant_parens(e: Expr) -> Expr {
    fn strip(b: &mut Box<Expr>) {
        let e = std::mem::replace(b.as_mut(), Expr::Ident(Ident::default()));
        **b = remove_redundant_parens(e);
    }
    match e {
        Expr::ParenExpr(p) => remove_redundant_parens(*p.x),
        Expr::ArrayType(mut a) => {
            strip(&mut a.elt);
            Expr::ArrayType(a)
        }
        Expr::StarExpr(mut s) => {
            strip(&mut s.x);
            Expr::StarExpr(s)
        }
        Expr::FuncType(mut f) => {
            let FuncType { params, results, .. } = &mut *f;
            for field in [params, results].into_iter().flatten().flat_map(|l| &mut l.list) {
                field.ty = field.ty.take().map(remove_redundant_parens);
            }
            Expr::FuncType(f)
        }
        Expr::MapType(mut m) => {
            strip(&mut m.key);
            strip(&mut m.value);
            Expr::MapType(m)
        }
        Expr::ChanType(mut c) => {
            let keep = required_chan_parens(&c).is_some();
            match c.value.as_mut() {
                Expr::ParenExpr(p) if keep => strip(&mut p.x),
                _ => strip(&mut c.value),
            }
            Expr::ChanType(c)
        }
        other => other,
    }
}

/// Renders nodes the way astfmt does, comments included.
///
/// go/printer writes the comments the parser hung on nodes (a struct field's
/// doc and trailing comment, a declaration's doc) even when it prints a lone
/// node. The analysis AST has none, so a node whose source holds a comment is
/// printed from a re-parse. Both the comment scan and the re-parse happen at
/// most once per file, and only once a finding needs them.
struct CommentedNodes<'p, 'a> {
    pass: &'p Pass<'a>,
    file: &'p File,
    groups: OnceCell<Vec<CommentGroup>>,
    reparsed: OnceCell<Option<guff_analysis::comments::Reparsed>>,
}

impl<'p, 'a> CommentedNodes<'p, 'a> {
    fn new(pass: &'p Pass<'a>, file: &'p File) -> Self {
        Self {
            pass,
            file,
            groups: OnceCell::new(),
            reparsed: OnceCell::new(),
        }
    }

    /// The re-parse, and the twin of the analysis node spanning `[pos, end)`
    /// in it: the node of a kind `span` answers for whose span is the same.
    /// `None` when the node's source has no comment.
    fn twin<T>(
        &self,
        pos: Pos,
        end: Pos,
        span: impl Fn(NodeRef<'_>) -> Option<(Pos, Pos)>,
        own: impl Fn(NodeRef<'_>) -> Option<T>,
    ) -> Option<(&Arc<FileSet>, T)> {
        let groups = self.groups.get_or_init(|| {
            guff_analysis::comments::scanned_file_comments(self.pass, self.file).unwrap_or_default()
        });
        let next = groups.partition_point(|g| g.pos() < pos);
        if groups.get(next).is_none_or(|g| g.pos() >= end) {
            return None;
        }
        let rep = self
            .reparsed
            .get_or_init(|| {
                guff_analysis::comments::reparse_with_comments(self.pass, self.file)
            })
            .as_ref()?;
        let decl = rep
            .file
            .decls
            .iter()
            .find(|d| rep.rebase(d.pos()) <= pos && end <= rep.rebase(d.end()))?;
        let mut found = None;
        walk::preorder(walk::decl_ref(decl), |n| {
            if span(n).is_some_and(|(p, e)| rep.rebase(p) == pos && rep.rebase(e) == end) {
                found = own(n);
            }
            found.is_none()
        });
        Some((&rep.fset, found?))
    }

    /// `astfmt` over the pass's `FileSet`, for a simple statement.
    fn stmt_text(&self, stmt: &Stmt) -> Option<String> {
        let own = |n: NodeRef<'_>| {
            Some(match n {
                NodeRef::ExprStmt(x) => Stmt::ExprStmt(x.clone()),
                NodeRef::SendStmt(x) => Stmt::SendStmt(x.clone()),
                NodeRef::IncDecStmt(x) => Stmt::IncDecStmt(x.clone()),
                _ => return None,
            })
        };
        let span = |n: NodeRef<'_>| match n {
            NodeRef::ExprStmt(x) => Some((x.x.pos(), x.x.end())),
            NodeRef::SendStmt(x) => Some((x.chan_.pos(), x.value.end())),
            NodeRef::IncDecStmt(x) => Some((x.x.pos(), Pos(x.tok_pos.0 + 2))),
            _ => None,
        };
        match self.twin(stmt.pos(), stmt.end(), span, own) {
            Some((fset, st)) => print_node(fset, PrintNode::Stmt(&st)),
            None => node_text_stmt(self.pass, stmt),
        }
    }

    /// `astfmt` over the pass's `FileSet`, for a call or an operand.
    fn expr_text(&self, expr: &Expr) -> Option<String> {
        let kind = walk::expr_ref(expr).kind();
        let twin = self.twin(
            expr.pos(),
            expr.end(),
            |n| (n.kind() == kind).then(|| node_ref_expr_span(n)).flatten(),
            node_ref_expr,
        );
        match twin {
            Some((fset, e)) => print_node(fset, PrintNode::Expr(&e)),
            None => node_text(self.pass, expr),
        }
    }
}

/// The addressable operands and calls [`CommentedNodes::expr_text`] prints, as
/// owned expressions. Anything else cannot hold a comment and be printed here.
fn node_ref_expr(n: NodeRef<'_>) -> Option<Expr> {
    Some(match n {
        NodeRef::CallExpr(x) => Expr::CallExpr(x.clone()),
        NodeRef::SelectorExpr(x) => Expr::SelectorExpr(x.clone()),
        NodeRef::IndexExpr(x) => Expr::IndexExpr(x.clone()),
        NodeRef::StarExpr(x) => Expr::StarExpr(x.clone()),
        NodeRef::ParenExpr(x) => Expr::ParenExpr(x.clone()),
        _ => return None,
    })
}

/// The span of a node [`node_ref_expr`] answers for, without the clone.
fn node_ref_expr_span(n: NodeRef<'_>) -> Option<(Pos, Pos)> {
    Some(match n {
        NodeRef::CallExpr(x) => (x.fun.pos(), Pos(x.rparen.0 + 1)),
        NodeRef::SelectorExpr(x) => (x.x.pos(), x.sel.end()),
        NodeRef::IndexExpr(x) => (x.x.pos(), Pos(x.rbrack.0 + 1)),
        NodeRef::StarExpr(x) => (x.star, x.x.end()),
        NodeRef::ParenExpr(x) => (x.lparen, Pos(x.rparen.0 + 1)),
        _ => return None,
    })
}

fn print_node(fset: &Arc<FileSet>, node: PrintNode<'_>) -> Option<String> {
    let mut buf: Vec<u8> = Vec::new();
    guff::printer::fprint(&mut buf, fset, node).ok()?;
    String::from_utf8(buf).ok()
}

/// `unnamedResultChecker.typeName`, which takes a **`types.Type`**, not a
/// syntax node:
///
/// ```go
/// case *types.Array, *types.Pointer, *types.Slice: return c.typeName(typ.Elem())
/// case *types.Named:                               return typ.Obj().Name()
/// default:                                         return ""
/// ```
///
/// The `default` is the whole point of the checker: every *unnamed* type —
/// `bool`, `int`, `string`, `[]string`, `map[k]v`, `chan T`, a func type —
/// answers the empty string, so two of them are "the same name" and the
/// results want naming. Reading the name off the syntax instead gave
/// `bool` → `"bool"` and `[]string` → `"string"`, which are different, so
/// `(bool, []string)` and `(int, string, error)` were never reported. fiber
/// carries ten `//nolint:gocritic // unnamedResult` directives on exactly those
/// shapes, and guff called every one of them unused.
///
/// Upstream does not call `Underlying()`, so a defined `type MySlice []int`
/// answers `"MySlice"` and is not followed into its element.
fn unnamed_result_type_name(pass: &Pass<'_>, ty: &Expr) -> String {
    let Some(id) = type_of(pass, ty) else {
        return String::new();
    };
    type_name_of(pass, id)
}

fn type_name_of(pass: &Pass<'_>, id: TypeId) -> String {
    use guff_types::arena::TypeData;
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return String::new();
    };
    let arena = &artifacts.types;
    match arena.get(id) {
        TypeData::Array(a) => type_name_of(pass, a.elem()),
        TypeData::Pointer(ptr) => type_name_of(pass, ptr.elem()),
        TypeData::Slice(sl) => type_name_of(pass, sl.elem()),
        TypeData::Named(_) => guff_types::named::named_obj(arena, id)
            .name(&artifacts.objects)
            .to_string(),
        _ => String::new(),
    }
}

fn ast_qualified_name(ty: &Expr) -> String {
    match ty {
        Expr::Ident(id) => id.name.clone(),
        Expr::SelectorExpr(sel) => {
            format!("{}.{}", expr_text(&sel.x).unwrap_or_default(), sel.sel.name)
        }
        Expr::ParenExpr(p) => ast_qualified_name(&p.x),
        _ => String::new(),
    }
}

fn is_error_type_expr(ty: &Expr) -> bool {
    ast_qualified_name(ty) == "error"
}

fn is_bool_type_expr(ty: &Expr) -> bool {
    ast_qualified_name(ty) == "bool"
}

fn result_num_fields(results: &FieldList) -> usize {
    let mut n = 0;
    for f in &results.list {
        if f.names.is_empty() {
            n += 1;
        } else {
            n += f.names.len();
        }
    }
    n
}

fn check_unnamed_result(
    pass: &Pass<'_>,
    f: &FuncDecl,
    check_exported: bool,
    pending: &mut Pending,
) {
    // Upstream: `if c.checkExported && !ast.IsExported(name) { return }` — the
    // param *narrows* the check to exported funcs rather than adding them.
    if check_exported && !is_exported(&f.name.name) {
        return;
    }
    // checkExported default false → only exported funcs (upstream inverted naming:
    // checkExported=false means skip unexported... wait:
    // `if c.checkExported && !ast.IsExported` → return
    // So when checkExported is false (default), it does NOT return for unexported —
    // it checks ALL functions. When checkExported is true, it only checks exported.
    // Actually: `if c.checkExported && !ast.IsExported(decl.Name.Name) { return }`
    // Default checkExported=false → never returns early → checks all. OK.

    let Some(results) = &f.ty.results else {
        return;
    };
    if results.list.is_empty() {
        return;
    }
    if results.list[0].names.first().is_some() {
        return; // named results
    }

    let fields: Vec<&Expr> = results.list.iter().filter_map(|f| f.ty.as_ref()).collect();
    if fields.is_empty() {
        return;
    }

    if result_num_fields(results) == 2 {
        if fields.len() < 2 {
            return;
        }
        let typ1 = fields[0];
        let typ2 = fields[1];
        let name1 = unnamed_result_type_name(pass, typ1);
        let name2 = unnamed_result_type_name(pass, typ2);
        let cond = (name1 != name2 && !name2.is_empty())
            || (!is_error_type_expr(typ1) && is_error_type_expr(typ2))
            || (!is_bool_type_expr(typ1) && is_bool_type_expr(typ2));
        if !cond {
            report(
                pending,
                f.ty.func.0 as u32,
                "unnamedResult",
                "consider giving a name to these results",
            );
        }
        return;
    }

    let mut seen: HashMap<String, bool> = HashMap::new();
    for (i, typ) in fields.iter().enumerate() {
        let name = unnamed_result_type_name(pass, typ);
        let is_last = i + 1 == fields.len();
        let cond = !seen.get(&name).copied().unwrap_or(false)
            || (is_last && (is_error_type_expr(typ) || is_bool_type_expr(typ)));
        if !cond {
            report(
                pending,
                f.ty.func.0 as u32,
                "unnamedResult",
                "consider giving a name to these results",
            );
            return;
        }
        seen.insert(name, true);
    }
}

fn check_why_no_lint(cg: &CommentGroup, pending: &mut Pending) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"^// *nolint(?::[^ ]+)? *(.*)$").expect("whyNoLint regex"));
    if cg.list.first().is_some_and(|c| c.text.starts_with("/*")) {
        return;
    }
    for comment in &cg.list {
        let Some(caps) = re.captures(&comment.text) else {
            continue;
        };
        let rest = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if !rest.starts_with("//") || rest.trim_start_matches("//").is_empty() {
            report(
                pending,
                cg.pos().0 as u32,
                "whyNoLint",
                "include an explanation for nolint directive",
            );
            return;
        }
    }
}

/// `hugeParam.sizeThreshold`'s default.
pub(crate) const DEFAULT_HUGE_PARAM_SIZE_THRESHOLD: i64 = 80;
/// `rangeValCopy.sizeThreshold`'s default.
pub(crate) const DEFAULT_RANGE_VAL_COPY_SIZE_THRESHOLD: i64 = 128;

/// Upstream `checkers.isUnitTestFunc`: `func TestXxx(*testing.T)` returning
/// nothing.
///
/// `rangeValCopy` and `rangeExprCopy` are the only two checkers that take a
/// `skipTestFuncs` param, and it **defaults to true** — so this is not an
/// unwired setting but part of their default behaviour. Their `EnterFunc`
/// returns false for such a function, which prunes the whole subtree (nested
/// `t.Run(..., func(t *testing.T) { ... })` closures included).
fn is_unit_test_func(pass: &Pass<'_>, decl: &FuncDecl) -> bool {
    if !decl.name.name.starts_with("Test") {
        return false;
    }
    if decl.ty.results.as_ref().is_some_and(|r| !r.list.is_empty()) {
        return false;
    }
    let Some(params) = decl.ty.params.as_ref() else {
        return false;
    };
    // `sig.Params().Len() == 1`: one field holding one name (`t *testing.T`)
    // or one unnamed field (`*testing.T`).
    if params.list.len() != 1 || params.list[0].names.len() > 1 {
        return false;
    }
    let Some(ty) = params.list[0].ty.as_ref() else {
        return false;
    };
    let Some(typ) = type_of(pass, ty) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    // Upstream compares `sig.Params().At(0).Type().String()`, so a renamed
    // import (`import tst "testing"`) still reads as `*testing.T`.
    type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    ) == "*testing.T"
}

fn is_stringer_method(decl: &FuncDecl) -> bool {
    if decl.recv.is_none() || decl.name.name != "String" {
        return false;
    }
    if decl.ty.params.as_ref().is_some_and(|p| !p.list.is_empty()) {
        return false;
    }
    let Some(results) = &decl.ty.results else {
        return false;
    };
    if results.list.len() != 1 {
        return false;
    }
    matches!(
        results.list[0].ty.as_ref(),
        Some(Expr::Ident(id)) if id.name == "string"
    )
}

/// Whether `types.Sizes.Alignof` (`in_align`) or `Sizeof` of `typ` runs into a
/// type parameter, where go/types panics.
fn layout_has_type_param(types: &TypeArena, objects: &ObjectArena, typ: TypeId, in_align: bool) -> bool {
    if is_type_param(types, typ) {
        return true;
    }
    match types.get(typ.underlying(types)) {
        // `Sizeof` stops at a zero length, `Alignof` does not look at it.
        TypeData::Array(a) => {
            (in_align || a.len() > 0) && layout_has_type_param(types, objects, a.elem(), in_align)
        }
        // `Sizeof(struct)` takes the offsets, hence every field's alignment.
        TypeData::Struct(s) => (0..s.num_fields()).any(|i| match objects.get(s.field(i)) {
            ObjectData::Var(v) => layout_has_type_param(types, objects, v.typ(), true),
            _ => false,
        }),
        _ => false,
    }
}

/// The sizes golangci-lint hands go-critic: `types.SizesFor("gc",
/// runtime.GOARCH)`, the architecture the linter itself *runs* on and not the
/// `GOARCH` being linted for. Every host guff is built for is 64-bit, and those
/// all share gc's `{8, 8}`.
fn critic_sizes() -> Sizes {
    default_sizes()
}

/// `CheckerContext.SizeOf`: no size for a type parameter, for a named generic
/// type (instantiated included; an alias of one is not a `*types.Named`), nor
/// where go/types would panic on a type parameter inside the layout.
fn critic_size_of(pass: &Pass<'_>, typ: TypeId) -> Option<i64> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let (types, objects) = (&artifacts.types, &artifacts.objects);
    if let TypeData::Named(n) = types.get(typ) {
        if n.type_params().is_some() || named_type_args(types, typ).is_some() {
            return None;
        }
    }
    if layout_has_type_param(types, objects, typ, false) {
        return None;
    }
    Some(critic_sizes().sizeof(types, objects, &artifacts.packages, typ))
}

fn check_huge_param_fields(
    pass: &Pass<'_>,
    fields: Option<&FieldList>,
    size_threshold: i64,
    pending: &mut Pending,
) {
    let Some(fl) = fields else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let Some(info) = pass.types_info() else {
        return;
    };
    for f in &fl.list {
        for id in &f.names {
            let typ = info
                .defs
                .get(&id.id)
                .copied()
                .flatten()
                .and_then(|oid| match artifacts.objects.get(oid) {
                    ObjectData::Var(v) => Some(v.typ()),
                    _ => None,
                })
                .or_else(|| f.ty.as_ref().and_then(|ty| type_of(pass, ty)));
            let Some(typ) = typ else {
                continue;
            };
            let Some(size) = critic_size_of(pass, typ) else {
                continue;
            };
            if size >= size_threshold {
                report(
                    pending,
                    id.pos().0 as u32,
                    "hugeParam",
                    format!(
                        "{} is heavy ({size} bytes); consider passing it by pointer",
                        id.name
                    ),
                );
            }
        }
    }
}

fn check_huge_param(
    pass: &Pass<'_>,
    f: &FuncDecl,
    size_threshold: i64,
    pending: &mut Pending,
) {
    if is_stringer_method(f) {
        return;
    }
    check_huge_param_fields(pass, f.recv.as_ref(), size_threshold, pending);
    check_huge_param_fields(pass, f.ty.params.as_ref(), size_threshold, pending);
}

fn check_range_val_copy(
    pass: &Pass<'_>,
    rs: &RangeStmt,
    size_threshold: i64,
    pending: &mut Pending,
) {
    let Some(value) = &rs.value else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let typ = type_of(pass, value)
        .or_else(|| {
            let info = pass.types_info()?;
            let Expr::Ident(id) = value else {
                return None;
            };
            let oid = info.defs.get(&id.id).copied().flatten()?;
            match artifacts.objects.get(oid) {
                ObjectData::Var(v) => Some(v.typ()),
                _ => None,
            }
        });
    let Some(typ) = typ else {
        return;
    };
    let Some(size) = critic_size_of(pass, typ) else {
        return;
    };
    if size >= size_threshold {
        report(
            pending,
            rs.for_.0 as u32,
            "rangeValCopy",
            format!("each iteration copies {size} bytes (consider pointers or indexing)"),
        );
    }
}

// --- batch 14: ptrToRefParam / tooManyResultsChecker / evalOrder /
// unlabelStmt / returnAfterHttpError / exposedSyncMutex --------------------

/// go-critic's `isRefType`: a type switch on the element **as written**, with
/// no `*types.Alias` arm. go/types materializes aliases, so `*any` — `any` is
/// an alias — is not a pointer to a reference type upstream, while
/// `*interface{}` and `*error` are; the same goes for any alias of a map,
/// channel or interface (trivy's `func unmarshalIntFirst(…, v *any)`).
fn is_ref_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    match artifacts.types.get(typ) {
        TypeData::Map(_) | TypeData::Chan(_) | TypeData::Interface(_) => true,
        TypeData::Named(_) => {
            let u = typ.underlying(&artifacts.types);
            matches!(artifacts.types.get(u), TypeData::Interface(_))
        }
        _ => false,
    }
}

fn check_ptr_to_ref_param_fields(
    nodes: &CommentedNodes<'_, '_>,
    fields: Option<&FieldList>,
    pending: &mut Pending,
) {
    let pass = nodes.pass;
    let Some(fl) = fields else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    for f in &fl.list {
        let Some(ty_expr) = &f.ty else {
            continue;
        };
        let Some(typ) = type_of(pass, ty_expr) else {
            continue;
        };
        // `c.ctx.TypeOf(param.Type).(*types.Pointer)`: an alias of a pointer
        // type is not a `*types.Pointer` either.
        let TypeData::Pointer(p) = artifacts.types.get(typ) else {
            continue;
        };
        if !is_ref_type(pass, p.elem()) {
            continue;
        }
        if f.names.is_empty() {
            let Some(ty_text) = nodes.expr_text(ty_expr) else {
                continue;
            };
            report(
                pending,
                f.pos().0 as u32,
                "ptrToRefParam",
                format!("consider to make non-pointer type for `{ty_text}`"),
            );
        } else {
            for id in &f.names {
                report(
                    pending,
                    id.pos().0 as u32,
                    "ptrToRefParam",
                    format!("consider `{}' to be of non-pointer type", id.name),
                );
            }
        }
    }
}

fn check_ptr_to_ref_param(nodes: &CommentedNodes<'_, '_>, f: &FuncDecl, pending: &mut Pending) {
    check_ptr_to_ref_param_fields(nodes, f.ty.params.as_ref(), pending);
    check_ptr_to_ref_param_fields(nodes, f.ty.results.as_ref(), pending);
}

fn check_too_many_results(f: &FuncDecl, max_results: usize, pending: &mut Pending) {
    let Some(results) = &f.ty.results else {
        return;
    };
    if result_num_fields(results) > max_results {
        report(
            pending,
            f.ty.func.0 as u32,
            "tooManyResultsChecker",
            format!(
                "function has more than {max_results} results, consider to simplify the function"
            ),
        );
    }
}

fn call_contains_addr_of(call: &CallExpr, id: &Ident) -> bool {
    let mut found = false;
    walk::inspect(NodeRef::CallExpr(call), |n| {
        let Some(n) = n else {
            return true;
        };
        if let NodeRef::UnaryExpr(u) = n {
            if u.op == Token::AND {
                if let Expr::Ident(x) = u.x.as_ref() {
                    if x.name == id.name {
                        found = true;
                    }
                }
            }
        }
        true
    });
    found
}

/// `hasPtrRecv`: the method object's own receiver, so a promoted method
/// answers for the embedded type.
fn has_ptr_recv(pass: &Pass<'_>, sel: &guff::ast::SelectorExpr) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(ObjectData::Func(method)) =
        object_of(pass, &sel.sel).map(|obj| artifacts.objects.get(obj))
    else {
        return false;
    };
    let Some(TypeData::Signature(sig)) = method.typ().map(|t| artifacts.types.get(t)) else {
        return false;
    };
    let Some(ObjectData::Var(recv)) = sig.recv().map(|r| artifacts.objects.get(r)) else {
        return false;
    };
    matches!(artifacts.types.get(recv.typ()), TypeData::Pointer(_))
}

fn check_eval_order(nodes: &CommentedNodes<'_, '_>, ret: &ReturnStmt, pending: &mut Pending) {
    if ret.results.len() < 2 {
        return;
    }
    let mut warn = |other: &Expr, call: &CallExpr| {
        if let Some(call_text) = nodes.expr_text(other) {
            report(
                pending,
                call.fun.pos().0 as u32,
                "evalOrder",
                format!("may want to evaluate {call_text} before the return statement"),
            );
        }
    };
    for res in &ret.results {
        let Expr::Ident(id) = res else {
            continue;
        };
        for other in &ret.results {
            let Expr::CallExpr(call) = other else {
                continue;
            };
            if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
                if exprs_equal(&sel.x, res) && has_ptr_recv(nodes.pass, sel) {
                    warn(other, call);
                }
            }
            if call_contains_addr_of(call, id) {
                warn(other, call);
            }
        }
    }
}

fn stmt_contains_goto(body: &BlockStmt) -> bool {
    let mut found = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if let Some(NodeRef::BranchStmt(br)) = n {
            if br.tok == Token::GOTO {
                found = true;
            }
        }
        true
    });
    found
}

fn can_break_from_stmt(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::RangeStmt(_)
            | Stmt::ForStmt(_)
            | Stmt::SwitchStmt(_)
            | Stmt::TypeSwitchStmt(_)
            | Stmt::SelectStmt(_)
    )
}

fn block_stmt_of(stmt: &Stmt) -> Option<&BlockStmt> {
    match stmt {
        Stmt::RangeStmt(s) => Some(&s.body),
        Stmt::ForStmt(s) => Some(&s.body),
        Stmt::SwitchStmt(s) => Some(&s.body),
        Stmt::TypeSwitchStmt(s) => Some(&s.body),
        Stmt::SelectStmt(s) => Some(&s.body),
        _ => None,
    }
}

fn is_loop_stmt(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::ForStmt(_) | Stmt::RangeStmt(_))
}

fn uses_label_in_block(body: &BlockStmt, label: &str) -> bool {
    let mut found = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if let Some(NodeRef::BranchStmt(br)) = n {
            if br.label.as_ref().is_some_and(|l| l.name == label)
                && (br.tok == Token::CONTINUE || br.tok == Token::BREAK)
            {
                found = true;
            }
        }
        true
    });
    found
}

fn nested_breakable_uses_label(body: &BlockStmt, label: &str) -> bool {
    let mut found = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        let Some(n) = n else {
            return true;
        };
        let (is_breakable, block) = match n {
            NodeRef::RangeStmt(s) => (true, Some(&s.body)),
            NodeRef::ForStmt(s) => (true, Some(&s.body)),
            NodeRef::SwitchStmt(s) => (true, Some(&s.body)),
            NodeRef::TypeSwitchStmt(s) => (true, Some(&s.body)),
            NodeRef::SelectStmt(s) => (true, Some(&s.body)),
            _ => (false, None),
        };
        if is_breakable {
            if let Some(block) = block {
                if uses_label_in_block(block, label) {
                    found = true;
                }
            }
        }
        true
    });
    found
}

fn find_labeled_continue(body: &BlockStmt, label: &str) -> Option<u32> {
    let mut found: Option<u32> = None;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        let Some(n) = n else {
            return true;
        };
        if matches!(n, NodeRef::SelectStmt(_)) {
            return false; // skip select subtrees (upstream FindNode skip)
        }
        if let NodeRef::BranchStmt(br) = n {
            if br.tok == Token::CONTINUE && br.label.as_ref().is_some_and(|l| l.name == label) {
                found = Some(br.tok_pos.0 as u32);
            }
        }
        true
    });
    found
}

fn check_unlabel_stmt(labeled: &LabeledStmt, pending: &mut Pending) {
    if !can_break_from_stmt(&labeled.stmt) {
        return;
    }
    let Some(body) = block_stmt_of(&labeled.stmt) else {
        return;
    };
    let name = &labeled.label.name;

    if !nested_breakable_uses_label(body, name) {
        report(
            pending,
            labeled.label.pos().0 as u32,
            "unlabelStmt",
            format!("label {name} is redundant"),
        );
        return;
    }

    if !is_loop_stmt(&labeled.stmt) {
        return;
    }
    if body.list.is_empty() {
        return;
    }
    let last = body.list.last().unwrap();
    if !is_loop_stmt(last) {
        return;
    }
    let Some(inner_body) = block_stmt_of(last) else {
        return;
    };
    if let Some(pos) = find_labeled_continue(inner_body, name) {
        report(
            pending,
            pos,
            "unlabelStmt",
            format!("change `continue {name}` to `break`"),
        );
    }
}

fn check_unlabel_stmt_func(f: &FuncDecl, pending: &mut Pending) {
    let Some(body) = &f.body else {
        return;
    };
    if stmt_contains_goto(body) {
        return;
    }
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if let Some(NodeRef::LabeledStmt(labeled)) = n {
            check_unlabel_stmt(labeled, pending);
        }
        true
    });
}

/// ``if $_ { $*_; http.Error($w, $err, $code) }``. gogrep compiles an `if`
/// without init and else into an instruction that rejects both, and `http` into
/// a package reference (so `(http.Error)(…)` is not it, and an alias is).
fn check_return_after_http_error(pass: &Pass<'_>, stmt: &IfStmt, pending: &mut Pending) {
    if stmt.init.is_some() || stmt.else_.is_some() {
        return;
    }
    let Some(Stmt::ExprStmt(es)) = stmt.body.list.last() else {
        return;
    };
    let Expr::CallExpr(call) = &es.x else {
        return;
    };
    if call.args.len() != 3
        || call.ellipsis.is_valid()
        || !is_bare_pkg_selector_call(call)
        || !code::call_name_is(pass, &call.fun, "net/http.Error")
    {
        return;
    }
    report(
        pending,
        call.args[0].pos().0 as u32,
        "returnAfterHttpError",
        "Possibly return is missed after the http.Error call",
    );
}

fn sync_mutex_embed_text(ty: &Expr) -> Option<String> {
    match ty {
        Expr::SelectorExpr(sel) => {
            let Expr::Ident(pkg) = sel.x.as_ref() else {
                return None;
            };
            if pkg.name != "sync" {
                return None;
            }
            if sel.sel.name == "Mutex" || sel.sel.name == "RWMutex" {
                return Some(format!("sync.{}", sel.sel.name));
            }
            None
        }
        Expr::StarExpr(s) => {
            let inner = sync_mutex_embed_text(&s.x)?;
            Some(format!("*{inner}"))
        }
        _ => None,
    }
}

fn check_exposed_sync_mutex(file: &File, pending: &mut Pending) {
    for decl in &file.decls {
        let Decl::GenDecl(g) = decl else {
            continue;
        };
        if g.tok != Some(Token::TYPE) {
            continue;
        }
        // The rules are written as `m.Match("type $x struct { …; sync.Mutex; … }")`,
        // which is a whole *declaration* pattern: it only matches a single-spec
        // `type` decl, and it reports at the `type` keyword — not at the field.
        let [Spec::TypeSpec(ts)] = g.specs.as_slice() else {
            continue;
        };
        if !is_exported(&ts.name.name) {
            continue;
        }
        let Expr::StructType(st) = &ts.ty else {
            continue;
        };
        for field in &st.fields.list {
            if !field.names.is_empty() {
                continue; // only embedded fields
            }
            let Some(ty) = &field.ty else {
                continue;
            };
            if let Some(text) = sync_mutex_embed_text(ty) {
                report(
                    pending,
                    g.tok_pos.0 as u32,
                    "exposedSyncMutex",
                    format!("don't embed {text}"),
                );
            }
        }
    }
}

// badLock / externalErrorReassign / uncheckedInlineErr / boolExprSimplify ------

fn mutex_method_call(call: &CallExpr) -> Option<(&Expr, &str)> {
    if !call.args.is_empty() {
        return None;
    }
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return None;
    };
    match sel.sel.name.as_str() {
        "Lock" | "Unlock" | "RLock" | "RUnlock" => Some((&sel.x, sel.sel.name.as_str())),
        _ => None,
    }
}

fn stmt_mutex_call(stmt: &Stmt) -> Option<(&Expr, &str, bool /* deferred */, u32)> {
    match stmt {
        Stmt::ExprStmt(es) => {
            let Expr::CallExpr(call) = &es.x else {
                return None;
            };
            let (recv, method) = mutex_method_call(call)?;
            Some((recv, method, false, es.x.pos().0 as u32))
        }
        Stmt::DeferStmt(d) => {
            let (recv, method) = mutex_method_call(&d.call)?;
            Some((recv, method, true, d.call.pos().0 as u32))
        }
        _ => None,
    }
}

fn check_bad_lock(pass: &Pass<'_>, stmts: &[Stmt], pending: &mut Pending) {
    for window in stmts.windows(2) {
        let Some((mu1, m1, deferred1, _)) = stmt_mutex_call(&window[0]) else {
            continue;
        };
        if deferred1 {
            continue;
        }
        let Some((mu2, m2, deferred2, pos2)) = stmt_mutex_call(&window[1]) else {
            continue;
        };
        // `Where(m["mu1"].Text == m["mu2"].Text)`: the source as written.
        let Some(mu1_src) = rule_text(pass, mu1) else {
            continue;
        };
        if rule_text(pass, mu2).as_deref() != Some(mu1_src.as_str()) {
            continue;
        }
        // `$mu1.Unlock()`: `fixedText` drops the `&` of `&mu` before the `.`.
        let mu_t = ruleguard_capture(pass, mu1, true)
            .map(|t| ruleguard_truncate(&t))
            .unwrap_or_else(|| "mu".into());
        match (m1, m2, deferred2) {
            ("Lock", "Unlock", false) | ("RLock", "RUnlock", false) => {
                report(
                    pending,
                    pos2,
                    "badLock",
                    "defer is missing, mutex is unlocked immediately",
                );
            }
            ("Lock", "RUnlock", true) => {
                report(
                    pending,
                    pos2,
                    "badLock",
                    "suspicious unlock, maybe Unlock was intended?",
                );
            }
            ("RLock", "Unlock", true) => {
                report(
                    pending,
                    pos2,
                    "badLock",
                    "suspicious unlock, maybe RUnlock was intended?",
                );
            }
            ("Lock", "Lock", true) => {
                report(
                    pending,
                    pos2,
                    "badLock",
                    format!("maybe defer {mu_t}.Unlock() was intended?"),
                );
            }
            ("RLock", "RLock", true) => {
                report(
                    pending,
                    pos2,
                    "badLock",
                    format!("maybe defer {mu_t}.RUnlock() was intended?"),
                );
            }
            _ => {}
        }
    }
}

/// `typep.HasBoolKind`: the type is `*types.Basic` **with kind exactly
/// `types.Bool`**.
///
/// Not "has the boolean property" — `types.UntypedBool` is a different kind and
/// fails this, which is load-bearing rather than pedantic. A comparison keeps
/// its untyped-bool type wherever nothing gives it a typed context, and the one
/// place that happens for whole expressions is an `if` or `for` **condition**:
/// `_ = x+1 > y` is `bool` (the assignment defaults it) and `if x+1 > y` is
/// `untyped bool`. So `boolExprSimplify` says nothing about a condition that is
/// exactly one comparison, and does report `if x+1 > y && ok`, where the `ok`
/// operand makes the whole condition typed.
fn type_is_boolean(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ).underlying(&artifacts.types);
    let TypeData::Basic(b) = artifacts.types.get(typ) else {
        return false;
    };
    b.kind() == BasicKind::Bool
}

fn type_has_float(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ).underlying(&artifacts.types);
    let TypeData::Basic(b) = artifacts.types.get(typ) else {
        return false;
    };
    b.info().contains(IS_FLOAT)
}

fn universe_error_type(pass: &Pass<'_>) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    for oid in artifacts.objects.ids() {
        let ObjectData::TypeName(tn) = artifacts.objects.get(oid) else {
            continue;
        };
        if tn.name() != "error" {
            continue;
        }
        if oid.pkg(&artifacts.objects).is_some() {
            continue;
        }
        return tn.typ();
    }
    None
}

fn implements_error(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(err) = universe_error_type(pass) else {
        return false;
    };
    type_implements(pass, typ, err)
}

fn check_external_error_reassign(
    pass: &Pass<'_>,
    assign: &AssignStmt,
    pending: &mut Pending,
) {
    if assign.tok != Some(Token::ASSIGN) || assign.lhs.len() != 1 || assign.rhs.len() != 1 {
        return;
    }
    let Expr::SelectorExpr(sel) = &assign.lhs[0] else {
        return;
    };
    let Expr::Ident(pkg) = sel.x.as_ref() else {
        return;
    };
    if !is_pkg_name(pass, pkg) {
        return;
    }
    let Some(typ) = type_of(pass, &assign.lhs[0]) else {
        return;
    };
    if !implements_error(pass, typ) {
        return;
    }
    report(
        pending,
        assign_pos(assign),
        "externalErrorReassign",
        "suspicious reassignment of error from another package",
    );
}

fn ident_type(pass: &Pass<'_>, id: &Ident) -> Option<TypeId> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    if let Some(Some(oid)) = info.defs.get(&id.id).copied() {
        if let ObjectData::Var(v) = artifacts.objects.get(oid) {
            return Some(v.typ());
        }
    }
    if let Some(oid) = info.uses.get(&id.id).copied() {
        if let ObjectData::Var(v) = artifacts.objects.get(oid) {
            return Some(v.typ());
        }
    }
    info.types.get(&id.id).map(|tav| tav.typ)
}

fn check_unchecked_inline_err(pass: &Pass<'_>, ifs: &IfStmt, pending: &mut Pending) {
    let Some(Stmt::AssignStmt(init)) = ifs.init.as_deref() else {
        return;
    };
    if !matches!(init.tok, Some(Token::DEFINE) | Some(Token::ASSIGN)) {
        return;
    }
    if init.rhs.len() != 1 || !matches!(init.rhs[0], Expr::CallExpr(_)) {
        return;
    }
    // Last LHS is the returned error (`err` / `_, err`).
    let Some(err_lhs) = init.lhs.last() else {
        return;
    };
    let Expr::Ident(err_id) = err_lhs else {
        return;
    };
    let Some(err_typ) = ident_type(pass, err_id) else {
        return;
    };
    if !implements_error(pass, err_typ) {
        return;
    }

    let Expr::BinaryExpr(cond) = &ifs.cond else {
        return;
    };
    if cond.op != Token::NEQ {
        return;
    }
    let err2 = if is_nil_ident(&cond.y) {
        cond.x.as_ref()
    } else if is_nil_ident(&cond.x) {
        cond.y.as_ref()
    } else {
        return;
    };
    let Expr::Ident(err2_id) = err2 else {
        return;
    };
    if err_id.name == err2_id.name {
        return;
    }
    let Some(err2_typ) = ident_type(pass, err2_id) else {
        return;
    };
    if !implements_error(pass, err2_typ) {
        return;
    }
    report(
        pending,
        err_id.pos().0 as u32,
        "uncheckedInlineErr",
        format!(
            "{} error is unchecked, maybe intended to check it instead of {}",
            err_id.name, err2_id.name
        ),
    );
}

/// `c.hasFloats`: some binary expression in `expr`, inside a call or a function
/// literal too, has an operand with a float in it.
fn contains_float_binary(pass: &Pass<'_>, expr: &Expr) -> bool {
    let mut found = false;
    guff::walk::preorder(guff::walk::expr_ref(expr), |n| {
        if let NodeRef::BinaryExpr(b) = n {
            found |= [&b.x, &b.y]
                .into_iter()
                .any(|e| type_of(pass, e).is_some_and(|t| type_has_float(pass, t)));
        }
        !found
    });
    found
}

/// go-ruleguard's `isPure` (`ruleguard/utils.go`) — the `m["x"].Pure` filter
/// every `rules.go` rule is written against.
///
/// This is **not** [`side_effect_free`]. go-critic has two whitelists that read
/// almost the same, and they disagree on three arms:
///
/// | arm | `typep.SideEffectFree` | ruleguard `isPure` |
/// |---|---|---|
/// | `ast.SliceExpr` | accepted | **rejected** (falls to `default`) |
/// | `ast.TypeAssertExpr` | accepted | **rejected** |
/// | `ast.FuncLit` | rejected | **accepted** |
///
/// The hand-written checkers (`mapKey`, `dupSubExpr`, `badCond`, `sortSlice`, …)
/// call `typep.SideEffectFree`; the `Where(… .Pure)` of a ruleguard rule calls
/// this one. guff used `side_effect_free` for both, so `equalFold` reported
/// `strings.ToLower(v.(string)) == t`, which upstream stays quiet on.
fn is_pure(pass: &Pass<'_>, expr: &Expr) -> bool {
    match expr {
        // `case *ast.BasicLit, *ast.Ident, *ast.FuncLit: return true`. A
        // function literal cannot reach any of the three rules that use this
        // filter (an assignment target, a `string` operand, an argument
        // compared with `astequal`), but it is what upstream says.
        Expr::BasicLit(_) | Expr::Ident(_) | Expr::FuncLit(_) => true,
        Expr::StarExpr(e) => is_pure(pass, &e.x),
        Expr::BinaryExpr(e) => is_pure(pass, &e.x) && is_pure(pass, &e.y),
        // The one operator upstream rejects is a channel receive.
        Expr::UnaryExpr(e) => e.op != Token::ARROW && is_pure(pass, &e.x),
        Expr::IndexExpr(e) => is_pure(pass, &e.x) && is_pure(pass, &e.index),
        Expr::SelectorExpr(e) => is_pure(pass, &e.x),
        Expr::ParenExpr(e) => is_pure(pass, &e.x),
        Expr::CompositeLit(e) => e.elts.iter().all(|x| is_pure(pass, x)),
        // The only call upstream accepts is a type conversion.
        Expr::CallExpr(e) => {
            is_type_expr(pass, &e.fun) && e.args.iter().all(|x| is_pure(pass, x))
        }
        _ => false,
    }
}

/// `typep.SideEffectFree`, the whitelist version: everything not listed is
/// assumed to have side effects. Unlike [`expr_is_safe`] this needs types, for
/// the one case where a call is safe — a conversion such as `MyString("a")`.
fn side_effect_free(pass: &Pass<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::BasicLit(_) | Expr::Ident(_) => true,
        Expr::StarExpr(e) => side_effect_free(pass, &e.x),
        Expr::BinaryExpr(e) => side_effect_free(pass, &e.x) && side_effect_free(pass, &e.y),
        // Upstream rejects exactly one operator: a channel receive.
        Expr::UnaryExpr(e) => e.op != Token::ARROW && side_effect_free(pass, &e.x),
        Expr::SliceExpr(e) => {
            side_effect_free(pass, &e.x)
                && e.low.as_ref().is_none_or(|x| side_effect_free(pass, x))
                && e.high.as_ref().is_none_or(|x| side_effect_free(pass, x))
                && e.max.as_ref().is_none_or(|x| side_effect_free(pass, x))
        }
        Expr::IndexExpr(e) => side_effect_free(pass, &e.x) && side_effect_free(pass, &e.index),
        Expr::SelectorExpr(e) => side_effect_free(pass, &e.x),
        Expr::ParenExpr(e) => side_effect_free(pass, &e.x),
        Expr::TypeAssertExpr(e) => side_effect_free(pass, &e.x),
        Expr::CompositeLit(e) => e.elts.iter().all(|x| side_effect_free(pass, x)),
        Expr::CallExpr(e) => {
            is_type_expr_syntax(pass, &e.fun) && e.args.iter().all(|x| side_effect_free(pass, x))
        }
        _ => false,
    }
}

/// `boolExprSimplifyChecker.simplifyBool`: `astutil.Apply` over a copy of the
/// expression, each node offered to the six rewrites after its children, the
/// first that applies winning. The copy keeps its positions, so what is left
/// of the source keeps its line breaks when it is printed.
struct SimplifyBool<'p, 'a> {
    pass: &'p Pass<'a>,
    has_floats: bool,
}

impl SimplifyBool<'_, '_> {
    /// `None` when nothing was rewritten.
    fn run(&self, expr: &Expr) -> Option<Expr> {
        let mut out = expr.clone();
        let mut changed = false;
        guff::rewrite::apply_post_expr(&mut out, &mut |e| changed |= self.post(e));
        changed.then_some(out)
    }

    fn post(&self, e: &mut Expr) -> bool {
        let new = match e {
            Expr::UnaryExpr(u) if u.op == Token::NOT => {
                Self::double_negation(u).or_else(|| self.invert_comparison(u))
            }
            Expr::BinaryExpr(b) => Self::negated_equals(b)
                .or_else(|| self.combine_checks(b))
                .or_else(|| Self::remove_inc_dec(b))
                .or_else(|| self.fold_ranges(b)),
            _ => None,
        };
        match new {
            Some(new) => {
                *e = new;
                true
            }
            None => false,
        }
    }

    /// `!!x` → `x`
    fn double_negation(neg: &UnaryExpr) -> Option<Expr> {
        match unparen_expr(&neg.x) {
            Expr::UnaryExpr(n) if n.op == Token::NOT => Some(unparen_expr(&n.x).clone()),
            _ => None,
        }
    }

    /// `!x == !y` → `x == y`
    fn negated_equals(b: &BinaryExpr) -> Option<Expr> {
        if b.op != Token::EQL {
            return None;
        }
        match (&*b.x, &*b.y) {
            (Expr::UnaryExpr(x), Expr::UnaryExpr(y)) if x.op == Token::NOT && y.op == Token::NOT => {
                Some(Expr::BinaryExpr(BinaryExpr { x: x.x.clone(), y: y.x.clone(), ..b.clone() }))
            }
            _ => None,
        }
    }

    /// `!(a < b)` → `a >= b`
    fn invert_comparison(&self, neg: &UnaryExpr) -> Option<Expr> {
        if self.has_floats {
            return None;
        }
        let Expr::BinaryExpr(cmp) = unparen_expr(&neg.x) else {
            return None;
        };
        let op = match cmp.op {
            Token::EQL => Token::NEQ,
            Token::NEQ => Token::EQL,
            Token::LSS => Token::GEQ,
            Token::GTR => Token::LEQ,
            Token::LEQ => Token::GTR,
            Token::GEQ => Token::LSS,
            _ => return None,
        };
        Some(Expr::BinaryExpr(BinaryExpr { op, ..cmp.clone() }))
    }

    /// `x > y || x == y` → `x >= y`
    fn combine_checks(&self, or: &BinaryExpr) -> Option<Expr> {
        if or.op != Token::LOR {
            return None;
        }
        let (Expr::BinaryExpr(lhs), Expr::BinaryExpr(rhs)) =
            (unparen_expr(&or.x), unparen_expr(&or.y))
        else {
            return None;
        };
        let op = match (lhs.op, rhs.op) {
            (Token::GTR, Token::EQL) | (Token::EQL, Token::GTR) => Token::GEQ,
            (Token::LSS, Token::EQL) | (Token::EQL, Token::LSS) => Token::LEQ,
            _ => return None,
        };
        (exprs_equal(&lhs.x, &rhs.x)
            && exprs_equal(&lhs.y, &rhs.y)
            && self.is_safe(&lhs.x)
            && self.is_safe(&lhs.y))
        .then(|| Expr::BinaryExpr(BinaryExpr { op, ..lhs.clone() }))
    }

    /// `x > y-1` → `x >= y`, `x+1 > y` → `x >= y`, and the other three.
    fn remove_inc_dec(cmp: &BinaryExpr) -> Option<Expr> {
        let (lhs_op, rhs_op, op) = match cmp.op {
            Token::GTR => (Token::ADD, Token::SUB, Token::GEQ),
            Token::GEQ => (Token::SUB, Token::ADD, Token::GTR),
            Token::LSS => (Token::SUB, Token::ADD, Token::LEQ),
            Token::LEQ => (Token::ADD, Token::SUB, Token::LSS),
            _ => return None,
        };
        // The operand of `x <op> 1`. A parenthesised one is not looked into.
        let one_off = |e: &Expr, op: Token| match e {
            Expr::BinaryExpr(b)
                if b.op == op && matches!(&*b.y, Expr::BasicLit(l) if l.value == "1") =>
            {
                Some(b.x.clone())
            }
            _ => None,
        };
        // `±1` on both sides is intentional.
        if let (Some(x), None) = (one_off(&cmp.x, lhs_op), one_off(&cmp.y, lhs_op)) {
            return Some(Expr::BinaryExpr(BinaryExpr { x, op, ..cmp.clone() }));
        }
        if let (Some(y), None) = (one_off(&cmp.y, rhs_op), one_off(&cmp.x, rhs_op)) {
            return Some(Expr::BinaryExpr(BinaryExpr { y, op, ..cmp.clone() }));
        }
        None
    }

    /// `x > 10 && x < 12` → `x == 11`, `x < 11 || x > 11` → `x != 11`
    fn fold_ranges(&self, e: &BinaryExpr) -> Option<Expr> {
        if self.has_floats {
            return None;
        }
        let (Expr::BinaryExpr(lhs), Expr::BinaryExpr(rhs)) = (&*e.x, &*e.y) else {
            return None;
        };
        let (Expr::BasicLit(l1), Expr::BasicLit(l2)) = (&*lhs.y, &*rhs.y) else {
            return None;
        };
        let (c1, c2) = (l1.value.parse::<i64>().ok()?, l2.value.parse::<i64>().ok()?);
        // The value the result compares with, relative to `c1`.
        let (op, delta) = match (e.op, lhs.op, rhs.op, c2.wrapping_sub(c1)) {
            (Token::LAND, Token::GTR, Token::LSS, 2) => (Token::EQL, 1),
            (Token::LAND, Token::GEQ, Token::LSS, 1) => (Token::EQL, 0),
            (Token::LAND, Token::GTR, Token::LEQ, 1) => (Token::EQL, 1),
            (Token::LAND, Token::GEQ, Token::LEQ, 0) => (Token::EQL, 0),
            (Token::LOR, Token::LSS, Token::GTR, 0) => (Token::NEQ, 0),
            (Token::LOR, Token::LEQ, Token::GTR, 1) => (Token::NEQ, 1),
            (Token::LOR, Token::LSS, Token::GEQ, 1) => (Token::NEQ, 0),
            (Token::LOR, Token::LEQ, Token::GEQ, 2) => (Token::NEQ, 1),
            _ => return None,
        };
        if !self.is_safe(&lhs.x) || !self.is_safe(&rhs.x) || !exprs_equal(&lhs.x, &rhs.x) {
            return None;
        }
        let mut out = lhs.clone();
        out.op = op;
        let mut lit = l1.clone();
        lit.value = c1.wrapping_add(delta).to_string();
        *out.y = Expr::BasicLit(lit);
        Some(Expr::BinaryExpr(out))
    }

    /// `typep.SideEffectFree` on the copy. The copy has no type information,
    /// so a conversion to a *named* type is a call like any other.
    fn is_safe(&self, expr: &Expr) -> bool {
        let mut named_call = false;
        guff::walk::preorder(guff::walk::expr_ref(expr), |n| {
            if let NodeRef::CallExpr(c) = n {
                let mut fun = &*c.fun;
                while let Expr::StarExpr(StarExpr { x, .. }) | Expr::ParenExpr(ParenExpr { x, .. }) = fun {
                    fun = x;
                }
                named_call |= matches!(fun, Expr::Ident(_) | Expr::SelectorExpr(_));
            }
            !named_call
        });
        !named_call && side_effect_free(self.pass, expr)
    }
}

/// `reported_end` is the end offset of the last expression this checker warned
/// about, and suppresses reports on that expression's operands.
///
/// Upstream simplifies an expression *recursively* and warns once, on the
/// outermost node — `(a >= b+1) && x` is reported as `(a > b) && x`, not as a
/// warning on the outer expression plus a second one on `a >= b+1`. The walk is
/// pre-order, so any expression starting before the last reported expression
/// ends is one of its operands.
fn check_bool_expr_simplify(
    pass: &Pass<'_>,
    expr: &Expr,
    reported_end: &mut u32,
    pending: &mut Pending,
) {
    if !matches!(expr, Expr::UnaryExpr(_) | Expr::BinaryExpr(_)) {
        return;
    }
    if (expr.pos().0 as u32) < *reported_end {
        return;
    }
    let Some(typ) = type_of(pass, expr) else {
        return;
    };
    if !type_is_boolean(pass, typ) {
        return;
    }
    let has_floats = contains_float_binary(pass, expr);
    let Some(simplified) = (SimplifyBool { pass, has_floats }).run(expr) else {
        return;
    };
    let (Some(orig), Some(simplified)) = (node_text(pass, expr), node_text(pass, &simplified)) else {
        return;
    };
    *reported_end = expr.end().0 as u32;
    report(
        pending,
        expr.pos().0 as u32,
        "boolExprSimplify",
        format!("can simplify `{orig}` to `{simplified}`"),
    );
}

/// Every node kind the file walk in [`run`] dispatches on.
///
/// Read off the `match` arms; anything not listed falls through to `_ => {}`,
/// so the mask changes nothing about which checks fire. It exists so the walk
/// can go through the shared inspector's flat event array instead of recursing
/// the tree again (PERF_TASKS_V3 V1-12).
///
/// **Adding a `NodeRef::X(..)` arm to that `match` means adding `X` here.**
/// Forgetting is silent — the arm simply never runs, and a checker that stops
/// firing looks exactly like a clean repository. Two things catch it: the
/// `gocritic` golden case asserts 180 findings (`compat/golden/run.sh`), and
/// `GUFF_INSPECT_MASKS=0` widens every mask back to `ALL`, so one binary run
/// twice over any corpus must produce identical findings.
const WALKED_KINDS: guff::walk::NodeMask = guff::node_mask!(
    AssignStmt,
    BasicLit,
    BinaryExpr,
    BlockStmt,
    CallExpr,
    CaseClause,
    CommClause,
    CompositeLit,
    DeferStmt,
    ForStmt,
    FuncDecl,
    FuncLit,
    GenDecl,
    IfStmt,
    IndexExpr,
    RangeStmt,
    ReturnStmt,
    SelectorExpr,
    SliceExpr,
    StarExpr,
    SwitchStmt,
    TypeAssertExpr,
    TypeSwitchStmt,
    UnaryExpr,
);

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "gocritic requires inspect analyzer".to_string())?
        .clone();

    let options = pass
        .settings::<GocriticOptions>("gocritic")
        .cloned()
        .unwrap_or_default();
    let set = enabled_set(&options);
    let params = options.check_settings.clone();

    let mut pending = Vec::new();
    let mut if_else_visited = HashSet::new();
    // Track pointer identity for if-else via id; also use a map for id==0 cases.
    let mut if_else_ptr: HashMap<usize, ()> = HashMap::new();
    let mut type_assert_visited: HashSet<usize> = HashSet::new();
    // End offset of the last expression `boolExprSimplify` reported — see
    // [`check_bool_expr_simplify`].
    let mut bool_expr_reported_end: u32 = 0;

    for file in pass.files() {
        let commented = CommentedNodes::new(pass, file);
        if enabled(&set, "valSwap") {
            for decl in &file.decls {
                if let guff::ast::Decl::FuncDecl(f) = decl {
                    if let Some(body) = &f.body {
                        walk_block_for_val_swap(pass, body, &mut pending);
                    }
                }
            }
        }
        if enabled(&set, "builtinShadowDecl") {
            for decl in &file.decls {
                check_builtin_shadow_decl(decl, &mut pending);
            }
        }
        if enabled(&set, "dupImport") {
            check_dup_import(pass, file, &mut pending);
        }
        if enabled(&set, "typeUnparen") {
            TypeUnparen {
                nodes: &commented,
                pending: &mut pending,
            }
            .walk_file();
        }
        if enabled(&set, "importShadow") {
            let imports = collect_import_names(pass, file);
            for decl in &file.decls {
                if let Decl::FuncDecl(f) = decl {
                    check_import_shadow_func(pass, f, &imports, &mut pending);
                }
            }
        }
        if enabled(&set, "exposedSyncMutex") {
            check_exposed_sync_mutex(file, &mut pending);
        }
        if enabled(&set, "unlabelStmt") {
            for decl in &file.decls {
                if let Decl::FuncDecl(f) = decl {
                    check_unlabel_stmt_func(f, &mut pending);
                }
            }
        }

        if enabled(&set, "typeDefFirst") {
            check_type_def_first(file, &mut pending);
        }
        if enabled(&set, "deferInLoop") {
            for decl in &file.decls {
                if let Decl::FuncDecl(FuncDecl { body: Some(body), .. }) = decl {
                    check_defer_in_loop(NodeRef::BlockStmt(body), false, &mut pending);
                }
            }
        }
        if enabled(&set, "unnecessaryDefer") {
            for decl in &file.decls {
                if let Decl::FuncDecl(f) = decl {
                    check_unnecessary_defer_func(&commented, f, &mut pending);
                }
            }
        }

        // `rangeValCopy` / `rangeExprCopy` prune unit-test functions in
        // `EnterFunc`, which stops upstream's walk from descending into them.
        // guff walks the file flat, so record the body spans up front and skip
        // range statements that fall inside one.
        let mut test_func_bodies: Vec<(u32, u32)> = Vec::new();
        if enabled(&set, "rangeValCopy") || enabled(&set, "rangeExprCopy") {
            for decl in &file.decls {
                if let Decl::FuncDecl(f) = decl {
                    if let Some(body) = f.body.as_ref() {
                        if is_unit_test_func(pass, f) {
                            test_func_bodies.push((body.lbrace.0 as u32, body.rbrace.0 as u32));
                        }
                    }
                }
            }
        }

        // The shared inspector's flat array instead of a fresh recursive walk
        // (PERF_TASKS_V3 V1-12). `walk::inspect` also fired the callback a
        // second time per node on the way back up (`f(None)`), which this
        // closure only ever answered `return true` to — so half the calls were
        // pure overhead. The `Some` sequence is identical either way, and the
        // callback never returned `false`, so nothing was being pruned.
        // Upstream's stmt / stmtList / localDef walkers iterate `f.Decls` and
        // descend only into `*ast.FuncDecl` bodies (`astwalk.stmtWalker`), so a
        // func literal in a package-level `var` initializer is invisible to all
        // 27 checkers built on them. guff walks the file flat, so those
        // checkers ask `scoped` instead of `enabled`, and argo-cd's
        // `validatorsByGroup` — an if/else-if/else inside a literal in a `var`
        // block — stops being an `ifElseChain` finding guff has alone.
        //
        // The other checkers in the same arms (`badLock`, `returnAfterHttpError`,
        // `sliceClear`, …) are expr- or ruleguard-based and do see those
        // initializers; they keep `enabled`.
        let func_body_spans: Vec<(u32, u32)> = file
            .decls
            .iter()
            .filter_map(|d| match d {
                Decl::FuncDecl(f) => f
                    .body
                    .as_ref()
                    .map(|b| (b.lbrace.0 as u32, b.rbrace.0 as u32)),
                _ => None,
            })
            .collect();
        let scoped = |name: &str, pos: guff::Pos| -> bool {
            if !enabled(&set, name) {
                return false;
            }
            let p = pos.0 as u32;
            func_body_spans.iter().any(|&(lo, hi)| p >= lo && p <= hi)
        };

        inspect.preorder_typed(WALKED_KINDS, std::slice::from_ref(file), |n| {
            match n {
                NodeRef::IfStmt(s) => {
                    if enabled(&set, "wrapperFunc") {
                        check_wrapper_func_cut_if(pass, s, &mut pending);
                    }
                    if scoped("elseif", s.if_) {
                        check_elseif(s, params.elseif_skip_balanced, &mut pending);
                    }
                    if scoped("dupBranchBody", s.if_) {
                        check_dup_branch_body(s, &mut pending);
                    }
                    if scoped("ifElseChain", s.if_) {
                        let key = s as *const _ as usize;
                        if if_else_ptr.insert(key, ()).is_none() {
                            check_if_else_chain(
                                s,
                                params.if_else_chain_min_threshold,
                                &mut if_else_visited,
                                &mut pending,
                            );
                        }
                    }
                    if scoped("nilValReturn", s.if_) {
                        check_nil_val_return(pass, s, &mut pending);
                    }
                    if scoped("initClause", s.if_) {
                        check_init_clause(&commented, "if", s.init.as_deref(), s.if_.0 as u32, &mut pending);
                    }
                    if scoped("typeAssertChain", s.if_) {
                        check_type_assert_chain(s, &mut type_assert_visited, &mut pending);
                    }
                    if scoped("sloppyReassign", s.if_) {
                        check_sloppy_reassign(&commented, s, &mut pending);
                    }
                    if enabled(&set, "returnAfterHttpError") {
                        check_return_after_http_error(pass, s, &mut pending);
                    }
                    if enabled(&set, "uncheckedInlineErr") {
                        check_unchecked_inline_err(pass, s, &mut pending);
                    }
                }
                NodeRef::SwitchStmt(s) => {
                    if scoped("singleCaseSwitch", s.switch) {
                        check_single_case_switch(s, &mut pending);
                    }
                    if scoped("defaultCaseOrder", s.switch) {
                        check_default_case_order(s, &mut pending);
                    }
                    if enabled(&set, "switchTrue") {
                        check_switch_true(pass, s, &mut pending);
                    }
                    if scoped("dupCase", s.switch) {
                        check_dup_case_switch(pass, s, &mut pending);
                    }
                    if scoped("emptyFallthrough", s.switch) {
                        check_empty_fallthrough(s, &mut pending);
                    }
                    if scoped("initClause", s.switch) {
                        check_init_clause(
                            &commented,
                            "switch",
                            s.init.as_deref(),
                            s.switch.0 as u32,
                            &mut pending,
                        );
                    }
                }
                NodeRef::TypeSwitchStmt(s) => {
                    if scoped("singleCaseSwitch", s.switch) {
                        check_single_case_type_switch(s, &mut pending);
                    }
                    if scoped("typeSwitchVar", s.switch) {
                        check_type_switch_var(pass, s, &mut pending);
                    }
                    if scoped("caseOrder", s.switch) {
                        check_case_order(pass, s, &mut pending);
                    }
                }
                NodeRef::ForStmt(s) => {
                    if scoped("badCond", s.for_) {
                        check_bad_cond_for(pass, s, &mut pending);
                    }
                    if scoped("nestingReduce", s.for_) {
                        check_nesting_reduce_for(&s.body, params.nesting_reduce_body_width, &mut pending);
                    }
                    if enabled(&set, "sliceClear") {
                        check_slice_clear(s, &mut pending);
                    }
                }
                NodeRef::RangeStmt(s) => {
                    if scoped("rangeAppendAll", s.for_) {
                        check_range_append_all(pass, s, &mut pending);
                    }
                    let in_test_func = test_func_bodies
                        .iter()
                        .any(|(lo, hi)| s.for_.0 as u32 >= *lo && (s.for_.0 as u32) <= *hi);
                    if scoped("rangeExprCopy", s.for_)
                        && !(in_test_func && params.range_expr_copy_skip_test_funcs)
                    {
                        check_range_expr_copy(&commented, s, params.range_expr_copy_size_threshold, &mut pending);
                    }
                    if scoped("rangeValCopy", s.for_)
                        && !(in_test_func && params.range_val_copy_skip_test_funcs)
                    {
                        check_range_val_copy(pass, s, params.range_val_copy_size_threshold, &mut pending);
                    }
                    if scoped("nestingReduce", s.for_) {
                        check_nesting_reduce_for(&s.body, params.nesting_reduce_body_width, &mut pending);
                    }
                }
                NodeRef::BinaryExpr(b) => {
                    if enabled(&set, "sloppyLen") {
                        check_sloppy_len(pass, b, &mut pending);
                    }
                    if enabled(&set, "dupSubExpr") {
                        check_dup_sub_expr(pass, b, &mut pending);
                    }
                    if scoped("badCond", b.op_pos) {
                        check_bad_cond_expr(pass, b, &mut pending);
                    }
                    if enabled(&set, "emptyStringTest") {
                        check_empty_string_test(pass, b, &mut pending);
                    }
                    if enabled(&set, "yodaStyleExpr") {
                        check_yoda_style(pass, b, &mut pending);
                    }
                    if enabled(&set, "weakCond") {
                        check_weak_cond(pass, b, &mut pending);
                    }
                    if enabled(&set, "truncateCmp") {
                        check_truncate_cmp(pass, b, params.truncate_cmp_skip_arch_dependent, &mut pending);
                    }
                    if enabled(&set, "preferFilepathJoin") {
                        check_prefer_filepath_join(pass, b, &mut pending);
                    }
                    if enabled(&set, "stringsCompare") {
                        check_strings_compare(pass, b, &mut pending);
                    }
                    if enabled(&set, "stringXbytes") {
                        check_string_xbytes(pass, NodeRef::BinaryExpr(b), &mut pending);
                    }
                    if enabled(&set, "wrapperFunc") {
                        check_wrapper_func_contains(pass, b, &mut pending);
                    }
                    if enabled(&set, "equalFold") {
                        check_equal_fold_strings(pass, b, &mut pending);
                    }
                    if enabled(&set, "timeExprSimplify") {
                        check_time_expr_simplify(pass, b, &mut pending);
                    }
                    if enabled(&set, "boolExprSimplify") {
                        check_bool_expr_simplify(
                            pass,
                            &Expr::BinaryExpr(b.clone()),
                            &mut bool_expr_reported_end,
                            &mut pending,
                        );
                    }
                }
                NodeRef::UnaryExpr(u) if enabled(&set, "boolExprSimplify") => {
                    check_bool_expr_simplify(
                        pass,
                        &Expr::UnaryExpr(u.clone()),
                        &mut bool_expr_reported_end,
                        &mut pending,
                    );
                }
                NodeRef::BasicLit(lit) => {
                    if enabled(&set, "octalLiteral") {
                        check_octal_literal(lit, &mut pending);
                    }
                    if enabled(&set, "hexLiteral") {
                        check_hex_literal(lit, &mut pending);
                    }
                }
                NodeRef::DeferStmt(d) if enabled(&set, "deferUnlambda") => {
                    check_defer_unlambda(pass, d, &mut pending);
                }
                NodeRef::GenDecl(g) if enabled(&set, "emptyDecl") => {
                    check_empty_decl(g, &mut pending);
                }
                NodeRef::SliceExpr(s) => {
                    if enabled(&set, "unslice") {
                        check_unslice(pass, s, &mut pending);
                    }
                    if enabled(&set, "offBy1") {
                        check_off_by1_slice(s, &mut pending);
                    }
                }
                NodeRef::IndexExpr(ix) => {
                    if enabled(&set, "offBy1") {
                        check_off_by1(pass, ix, &mut pending);
                    }
                    if enabled(&set, "preferDecodeRune") {
                        check_prefer_decode_rune(pass, ix, &mut pending);
                    }
                    if enabled(&set, "underef") {
                        check_underef_array(pass, ix, &mut pending);
                    }
                }
                NodeRef::CompositeLit(lit) if enabled(&set, "mapKey") => {
                    check_map_key(pass, lit, &mut pending);
                }
                NodeRef::FuncLit(fl) if enabled(&set, "unlambda") => {
                    check_unlambda(pass, fl, &mut pending);
                }
                NodeRef::StarExpr(s) => {
                    if enabled(&set, "newDeref") {
                        check_new_deref(pass, s, &mut pending);
                    }
                    if enabled(&set, "flagDeref") {
                        check_flag_deref(pass, s, &mut pending);
                    }
                }
                NodeRef::AssignStmt(a) => {
                    if scoped("appendAssign", a.tok_pos) {
                        check_append_assign(pass, a, &mut pending);
                    }
                    if enabled(&set, "assignOp") {
                        check_assign_op(pass, a, &mut pending);
                    }
                    if scoped("sqlQuery", a.tok_pos) {
                        check_sql_query(pass, a, &mut pending);
                    }
                    if enabled(&set, "badSorting") {
                        check_bad_sorting(pass, a, &mut pending);
                    }
                    if enabled(&set, "externalErrorReassign") {
                        check_external_error_reassign(pass, a, &mut pending);
                    }
                }
                // `paramTypeCombine` alone overrides `EnterFunc`; the default
                // skips a function without a body.
                NodeRef::FuncDecl(f) if f.body.is_none() => {
                    if enabled(&set, "paramTypeCombine") {
                        check_param_type_combine(pass, f, &mut pending);
                    }
                }
                NodeRef::FuncDecl(f) => {
                    if enabled(&set, "captLocal") {
                        check_capt_local(pass, f, params.capt_local_params_only, &mut pending);
                    }
                    if enabled(&set, "exitAfterDefer") {
                        check_exit_after_defer(pass, f, &mut pending);
                    }
                    if enabled(&set, "builtinShadow") {
                        check_builtin_shadow_func(pass, f, &mut pending);
                    }
                    if enabled(&set, "paramTypeCombine") {
                        check_param_type_combine(pass, f, &mut pending);
                    }
                    if enabled(&set, "unnamedResult") {
                        check_unnamed_result(
                            pass,
                            f,
                            params.unnamed_result_check_exported,
                            &mut pending,
                        );
                    }
                    if enabled(&set, "hugeParam") {
                        check_huge_param(pass, f, params.huge_param_size_threshold, &mut pending);
                    }
                    if enabled(&set, "ptrToRefParam") {
                        check_ptr_to_ref_param(&commented, f, &mut pending);
                    }
                    if enabled(&set, "tooManyResultsChecker") {
                        check_too_many_results(f, params.too_many_results_max, &mut pending);
                    }
                }
                NodeRef::ReturnStmt(r) if scoped("evalOrder", r.return_) => {
                    check_eval_order(&commented, r, &mut pending);
                }
                NodeRef::CallExpr(c) => {
                    let name = CallName::new(c);
                    if enabled(&set, "badCall") {
                        check_bad_call(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "dupArg") {
                        check_dup_arg(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "flagName") {
                        check_flag_name(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "argOrder") {
                        check_arg_order(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "regexpMust") {
                        check_regexp_must(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "wrapperFunc") {
                        check_wrapper_func(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "filepathJoin") {
                        check_filepath_join(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "dupOption") {
                        check_dup_option(pass, c, &mut pending);
                    }
                    if enabled(&set, "methodExprCall") {
                        check_method_expr_call(pass, c, &mut pending);
                    }
                    if enabled(&set, "regexpPattern") {
                        check_regexp_pattern(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "badRegexp") {
                        check_bad_regexp(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "regexpSimplify") {
                        check_regexp_simplify(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "sortSlice") {
                        check_sort_slice(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "httpNoBody") {
                        check_http_no_body(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "indexAlloc") {
                        check_index_alloc(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "preferWriteByte") {
                        check_prefer_write_byte(pass, c, &mut pending);
                    }
                    if enabled(&set, "preferFprint") {
                        check_prefer_fprint(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "preferStringWriter") {
                        check_prefer_string_writer(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "dynamicFmtString") {
                        check_dynamic_fmt_string(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "stringConcatSimplify") {
                        check_string_concat_simplify(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "badSyncOnceFunc") {
                        check_bad_sync_once_func_call(pass, c, &mut pending);
                    }
                    if enabled(&set, "zeroByteRepeat") {
                        check_zero_byte_repeat(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "equalFold") {
                        check_equal_fold_bytes(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "sprintfQuotedString") {
                        check_sprintf_quoted_string(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "redundantSprint") {
                        check_redundant_sprint(pass, c, &name, &mut pending);
                    }
                    if enabled(&set, "stringXbytes") {
                        check_string_xbytes(pass, NodeRef::CallExpr(c), &mut pending);
                    }
                }
                NodeRef::SelectorExpr(sel) if enabled(&set, "underef") => {
                    check_underef(pass, sel, params.underef_skip_recv_deref, &mut pending);
                }
                NodeRef::TypeAssertExpr(a) if enabled(&set, "sloppyTypeAssert") => {
                    check_sloppy_type_assert(pass, a, &mut pending);
                }
                NodeRef::BlockStmt(b) => {
                    if scoped("unnecessaryBlock", b.lbrace) {
                        check_unnecessary_block_in_list(&b.list, &mut pending);
                    }
                    if enabled(&set, "syncMapLoadAndDelete") {
                        check_sync_map_load_and_delete(pass, &b.list, &mut pending);
                    }
                    if enabled(&set, "badSyncOnceFunc") {
                        check_bad_sync_once_func_stmts(pass, &b.list, &mut pending);
                    }
                    if scoped("appendCombine", b.lbrace) {
                        check_append_combine(&b.list, &mut pending);
                    }
                    if enabled(&set, "badLock") {
                        check_bad_lock(pass, &b.list, &mut pending);
                    }
                    if enabled(&set, "wrapperFunc") {
                        check_wrapper_func_cut_list(pass, &b.list, &mut pending);
                    }
                    if enabled(&set, "offBy1") {
                        check_off_by1_list(pass, &b.list, &mut pending);
                    }
                }
                NodeRef::CaseClause(c) => {
                    if scoped("unnecessaryBlock", c.case) {
                        check_unnecessary_block_case(&c.body, &mut pending);
                    }
                    if scoped("appendCombine", c.case) {
                        check_append_combine(&c.body, &mut pending);
                    }
                    if enabled(&set, "badLock") {
                        check_bad_lock(pass, &c.body, &mut pending);
                    }
                    if enabled(&set, "wrapperFunc") {
                        check_wrapper_func_cut_list(pass, &c.body, &mut pending);
                    }
                    if enabled(&set, "offBy1") {
                        check_off_by1_list(pass, &c.body, &mut pending);
                    }
                }
                NodeRef::CommClause(c) => {
                    if scoped("unnecessaryBlock", c.case) {
                        check_unnecessary_block_case(&c.body, &mut pending);
                    }
                    if scoped("appendCombine", c.case) {
                        check_append_combine(&c.body, &mut pending);
                    }
                    if enabled(&set, "badLock") {
                        check_bad_lock(pass, &c.body, &mut pending);
                    }
                    if enabled(&set, "wrapperFunc") {
                        check_wrapper_func_cut_list(pass, &c.body, &mut pending);
                    }
                    if enabled(&set, "offBy1") {
                        check_off_by1_list(pass, &c.body, &mut pending);
                    }
                }
                _ => {}
            }
        });
    }

    run_comment_checks(pass, &set, &params, &mut pending);

    // go-critic runs one checker at a time, in checker-name order, so its
    // warnings reach golangci-lint grouped by checker. That order is load
    // bearing: `issues.uniq-by-line` (on by default) keeps only the *first*
    // gocritic issue per source line, so when two checkers fire on one line the
    // alphabetically earlier name wins — `tooManyResultsChecker` over
    // `unnamedResult`, `preferFprint` over `preferStringWriter`. guff walks
    // every checker in a single pass, so the tiebreak has to be restored here.
    //
    // Sorting by (line, checker) rather than by checker alone picks the same
    // winner per line while leaving the emitted order in source order — grouping
    // a file's findings by checker would be the faithful *pipeline* order, but
    // golangci-lint sorts before display and guff does not. Within one checker
    // the sort is stable, so walk order decides (two `captLocal` names on one
    // line keep their left-to-right order, as upstream does).
    let line_of = |pos: u32| {
        let p = pass.fset().position(Pos(pos as i64));
        (p.filename, p.line)
    };
    pending.sort_by(|a, b| {
        line_of(a.0)
            .cmp(&line_of(b.0))
            .then_with(|| checker_of(&a.1).cmp(checker_of(&b.1)))
    });

    for (pos, message, edit) in pending {
        let Some(edit) = edit else {
            pass.reportf(pos, message);
            continue;
        };
        // golangci's gocritic wrapper (runOnFile) builds the fix without a
        // Message.
        pass.report(Diagnostic {
            pos,
            message,
            suggested_fixes: vec![SuggestedFix {
                message: String::new(),
                text_edits: vec![edit],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "gocritic",
        doc: "Provides diagnostics that check for bugs, performance and style issues.",
        url: "https://github.com/go-critic/go-critic",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod selector_tests {
    use super::*;

    #[test]
    fn gocritic_default_checks_are_exactly_the_untagged_ones() {
        // `DEFAULT_CHECKS` is a hand-written list; upstream has no such list at
        // all, only the predicate. Keeping the two in step by hand is what
        // fails silently when a checker is ported — so assert the derivation
        // instead of the list.
        let mut derived: Vec<&str> = implemented_checks().filter(|n| is_enabled_by_default(n)).collect();
        derived.sort_unstable();
        let mut declared: Vec<&str> = DEFAULT_CHECKS.to_vec();
        declared.sort_unstable();
        assert_eq!(derived, declared);
    }

    #[test]
    fn gocritic_every_implemented_check_has_tags() {
        // A checker with no tags is enabled by default (it carries no opt-in
        // tag) and can never be reached by `enabled-tags` — the two halves of
        // the same omission, and neither one looks like a bug from the outside.
        let untagged: Vec<&str> = implemented_checks()
            .filter(|n| check_tags(n).is_empty())
            .collect();
        assert!(untagged.is_empty(), "checkers with no tags: {untagged:?}");
    }
}

#[cfg(test)]
mod comment_scan_tests {
    use super::*;

    fn key(cgs: &[CommentGroup]) -> Vec<Vec<(i64, String)>> {
        cgs.iter()
            .map(|g| g.list.iter().map(|c| (c.slash.0, c.text.clone())).collect())
            .collect()
    }

    /// The scanned groups and the decl-scope parse stand in for the full
    /// comment re-parse (PERF_TASKS_V9 §V9-50); both must see exactly what it
    /// sees. Swept over 299,569 corpus and golden files with no mismatch; these
    /// are the shapes the grouping rule branches on.
    #[test]
    fn scan_and_decl_parse_match_the_full_reparse() {
        let src = br#"// Package p doc.
package p // trailing on package

import (
	"fmt" // trailing import
	// "os"
	/* "io" */
)

// Deprecated: use G.
func F() { // trailing brace
	x := 1 // trailing a
	// next line, own group
	// joins

	/* block
	spanning */ // same line as block end
	// after block
	_ = x
	fmt.Println() /* b1 */ /* b2 */
	// tail
}

type T struct {
	// Deprecated: field.
	A int // trailing field
	B struct {
		// Deprecated: nested.
		C int
	}
}

var v = func() int {
	// inside a func literal
	return 1
}()

const (
	// Deprecated: c1.
	c1 = 1
	c2 = 2 // c2 trailing
)
// detached at the end
"#;
        let path = Path::new("p.go");
        let (_, full) = reparse_with_comments(path, Some(src), COMMENT_REPARSE_MODE).unwrap();
        let (_, groups) = scan_comment_groups(path, Some(src)).unwrap();
        assert_eq!(key(&groups), key(&full.comments));
        assert!(groups.len() > 10);

        let (_, light) = reparse_with_comments(path, Some(src), DECL_REPARSE_MODE).unwrap();
        let docs = |f: &File| -> Vec<CommentGroup> {
            declaration_docs(f).into_iter().cloned().collect()
        };
        assert_eq!(key(&docs(&light)), key(&docs(&full)));
        assert_eq!(docs(&full).len(), 4);
        assert_eq!(key(light.doc.as_slice()), key(full.doc.as_slice()));
        let (mut a, mut b) = (Vec::new(), Vec::new());
        check_commented_out_import(&full, &mut a);
        check_commented_out_import(&light, &mut b);
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        assert_eq!(a.len(), 2);
    }

    /// A `//line` directive inside a body moves the reported line of every
    /// comment after it. The decl-scope parse skips the body byte by byte and
    /// never registers the directive, so its positions must be read through
    /// the scan's FileSet, whose line table is the full parse's.
    #[test]
    fn scan_fileset_keeps_line_directives_in_skipped_bodies() {
        let src = b"package p\n\nfunc f() {\n//line gen.y:40\n\t//no space\n}\n\n// deprecated: use H.\nfunc G() {}\n";
        let path = Path::new("p.go");
        let (full_fs, full) = reparse_with_comments(path, Some(src), COMMENT_REPARSE_MODE).unwrap();
        let (scan_fs, _) = scan_comment_groups(path, Some(src)).unwrap();
        let (decl_fs, light) = reparse_with_comments(path, Some(src), DECL_REPARSE_MODE).unwrap();
        let doc = declaration_docs(&light)[0].list[0].slash;
        assert_eq!(doc, declaration_docs(&full)[0].list[0].slash);
        let line = |fs: &FileSet| fs.position(doc).line;
        assert_eq!(line(&scan_fs), line(&full_fs));
        assert_eq!(line(&full_fs), 43);
        assert_ne!(line(&decl_fs), line(&full_fs));
    }
}
