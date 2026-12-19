//! `sortslice` — the first argument of `sort.Slice` must be a slice.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/sortslice`
//! (x/tools v0.52.0).
//!
//! The pass is skipped for a package that does not import `sort` directly
//! (`typesinternal.Imports`). An argument whose underlying type is a slice or
//! an interface is accepted — a type parameter counts as its constraint
//! interface, so `sort.Slice(t, …)` with `T ~[]int` is silent too — and a
//! multi-valued `sort.Slice(f())` is judged by its first result, but reported
//! with the whole tuple's type. The message prints the type with Go's nil
//! qualifier (full package paths), and an untyped `nil` as `untyped nil`.
//!
//! Three shapes carry a SuggestedFix whose text upstream builds as a new AST
//! node around the argument and prints with `format.Node`: an array gets
//! `[:]`, a pointer to a slice gets `*`, and a nullary function returning a
//! slice gets `()`. Printing the node — rather than gluing the source text —
//! matters where go/printer adds parentheses (`*pa` sliced is `(*pa)[:]`).

use std::sync::OnceLock;

use guff::ast::{CallExpr, Expr, SliceExpr, StarExpr};
use guff::format;
use guff::node_mask;
use guff::position::{Pos, NO_POS};
use guff::printer::PrintNode;
use guff::walk::NodeRef;
use guff_analysis::code::callee_full_name;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::arena::{TypeArena, TypeData};
use guff_types::signature::{signature_params, signature_results};
use guff_types::tuple::{tuple_at, tuple_len};
use guff_types::TypeId;

const CALLEES: [&str; 3] = ["sort.Slice", "sort.SliceStable", "sort.SliceIsSorted"];

fn print(pass: &Pass<'_>, node: &Expr) -> String {
    let mut buf = Vec::new();
    // `format.Node`'s error is discarded upstream too; an empty edit is what
    // its empty buffer would have written.
    let _ = format::node(&mut buf, pass.fset(), PrintNode::Expr(node));
    String::from_utf8_lossy(&buf).into_owned()
}

/// The `[:]` / `*` / `()` fix for `arg` of type `typ`, if one of the three
/// shapes applies.
fn suggested_fix(
    pass: &Pass<'_>,
    types: &TypeArena,
    objects: &guff_types::arena::ObjectArena,
    arg: &Expr,
    typ: TypeId,
) -> Option<SuggestedFix> {
    let (message, node) = match types.get(typ.underlying(types)) {
        TypeData::Array(_) => {
            let end = arg.end();
            (
                "Get a slice of the full array",
                Expr::SliceExpr(SliceExpr {
                    x: Box::new(arg.clone()),
                    lbrack: Pos(end.0 + 1),
                    low: None,
                    high: None,
                    max: None,
                    slice3: false,
                    rbrack: Pos(end.0 + 3),
                    id: 0,
                }),
            )
        }
        TypeData::Pointer(p) => {
            if !matches!(types.get(p.elem().underlying(types)), TypeData::Slice(_)) {
                return None;
            }
            (
                "Dereference the pointer to the slice",
                Expr::StarExpr(StarExpr {
                    star: NO_POS,
                    x: Box::new(arg.clone()),
                    id: 0,
                }),
            )
        }
        TypeData::Signature(_) => {
            let sig = typ.underlying(types);
            if tuple_len(types, signature_params(types, sig)) != 0 {
                return None;
            }
            let results = signature_results(types, sig);
            if tuple_len(types, results) != 1 {
                return None;
            }
            let result = tuple_at(types, results?, 0).typ(objects)?;
            if !matches!(types.get(result.underlying(types)), TypeData::Slice(_)) {
                return None;
            }
            (
                "Call the function",
                Expr::CallExpr(CallExpr {
                    fun: Box::new(arg.clone()),
                    lparen: NO_POS,
                    args: Vec::new(),
                    ellipsis: NO_POS,
                    rparen: NO_POS,
                    id: 0,
                }),
            )
        }
        _ => return None,
    };
    Some(SuggestedFix {
        message: message.into(),
        text_edits: vec![TextEdit {
            pos: arg.pos().0 as u32,
            end: arg.end().0 as u32,
            new_text: print(pass, &node),
            empty_non_nil: false,
        }],
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if !pass.pkg().imports.contains_key("sort") {
        return Ok(None); // doesn't directly import sort
    }
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "sortslice requires inspect analyzer".to_string())?
        .clone();
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return Ok(None);
    };
    let types = &artifacts.types;
    let objects = &artifacts.objects;

    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |n| {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        let Some(callee) = callee_full_name(pass, call) else {
            return;
        };
        if !CALLEES.contains(&callee.as_str()) {
            return;
        }
        let Some(arg) = call.args.first() else {
            return;
        };
        let Some(orig) = info.types.get(&arg.id()).map(|tv| tv.typ) else {
            return;
        };

        // Special case for Slice(f(...)): judge the first result.
        let mut typ = orig;
        if let TypeData::Tuple(t) = types.get(typ) {
            if t.is_empty() {
                return;
            }
            match t.at(0).typ(objects) {
                Some(first) => typ = first,
                None => return,
            }
        }
        if matches!(
            types.get(typ.underlying(types)),
            TypeData::Slice(_) | TypeData::Interface(_)
        ) {
            return;
        }

        // Report with the original type: the tuple, not its first element.
        let fix = suggested_fix(pass, types, objects, arg, orig);
        let typ_str = guff_types::typestring::type_string(
            types,
            objects,
            &artifacts.packages,
            orig,
            None,
        );
        pending.push(Diagnostic {
            pos: call.pos().0 as u32,
            end: call.end().0 as u32,
            message: format!("{callee}'s argument must be a slice; is called with {typ_str}"),
            suggested_fixes: fix.into_iter().collect(),
            ..Diagnostic::default()
        });
    });

    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "sortslice",
        doc: "check the argument type of sort.Slice",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/sortslice",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
