//! The SQL builder checks of unqueryvet v1.5.4 (`internal/analyzer/sqlbuilders`),
//! the eight golangci-lint can turn on. The others upstream has (sqlc, goqu, rel,
//! reform) are never on there.
//!
//! What a call is of is asked of its receiver's type, so a run nothing type-checks
//! has no findings here. Everything after that goes by the names of the methods.
//! Neither parentheses nor constants are looked through.

use std::borrow::Cow;

use guff::ast::{CallExpr, Expr};
use guff_analysis::{code, Pass};
use guff_types::arena::{ObjectData, ObjectId, TypeData, TypeId};

use crate::options::UnqueryvetSqlBuilders;
use crate::unqueryvet::{string_literal, to_upper, trim_quotes};

type Message = Cow<'static, str>;

/// The path a library's packages start with, whether its package functions count
/// next to the methods of its types, and its checks.
struct Library {
    path: &'static str,
    package_functions: bool,
    enabled: fn(&UnqueryvetSqlBuilders) -> bool,
    check: fn(&CallExpr, &mut Found),
}

/// In the order of upstream's `NewRegistry`.
const LIBRARIES: [Library; 8] = [
    Library {
        path: "github.com/Masterminds/squirrel",
        package_functions: true,
        enabled: |o| o.squirrel,
        check: squirrel,
    },
    Library {
        path: "gorm.io/gorm",
        package_functions: false,
        enabled: |o| o.gorm,
        check: gorm,
    },
    Library {
        path: "github.com/jmoiron/sqlx",
        package_functions: false,
        enabled: |o| o.sqlx,
        check: sqlx,
    },
    Library { path: "entgo.io/ent", package_functions: false, enabled: |o| o.ent, check: ent },
    Library {
        path: "github.com/jackc/pgx",
        package_functions: false,
        enabled: |o| o.pgx,
        check: pgx,
    },
    Library {
        path: "github.com/uptrace/bun",
        package_functions: false,
        enabled: |o| o.bun,
        check: bun,
    },
    Library {
        path: "github.com/volatiletech/sqlboiler",
        package_functions: true,
        enabled: |o| o.sqlboiler,
        check: sqlboiler,
    },
    Library {
        path: "github.com/go-jet/jet",
        package_functions: false,
        enabled: |o| o.jet,
        check: jet,
    },
];

/// Findings in the order upstream reports them. Every one is at the start of the
/// call: a chain and all the calls in it start at the same place.
#[derive(Default)]
struct Found(Vec<Message>);

impl Found {
    fn add_if(&mut self, found: bool, message: impl Into<Message>) {
        if found {
            self.0.push(message.into());
        }
    }
}

/// Upstream `Registry.Check`.
pub(crate) fn check(
    pass: &Pass<'_>,
    enabled: &UnqueryvetSqlBuilders,
    call: &CallExpr,
) -> Vec<Message> {
    let mut found = Found::default();
    let Some((path, of_type)) = callee_package(pass, call) else { return found.0 };
    // No path starts with two of them.
    let library = LIBRARIES.iter().find(|l| path.starts_with(l.path));
    if let Some(l) = library.filter(|l| (of_type || l.package_functions) && (l.enabled)(enabled)) {
        (l.check)(call, &mut found);
    }
    found.0
}

/// The path of the package the receiver's type is declared in (`true`), or of the
/// one the function is selected from (`false`). A function called by its name
/// alone, which only jet asks for, counts as the former.
fn callee_package<'p>(pass: &'p Pass<'_>, call: &CallExpr) -> Option<(&'p str, bool)> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let path_of = |obj: ObjectId| {
        obj.pkg(&artifacts.objects).map(|pkg| artifacts.packages.get(pkg).path())
    };
    let sel = match &*call.fun {
        Expr::SelectorExpr(sel) => sel,
        Expr::Ident(id) => {
            let path = path_of(*info.uses.get(&id.id)?)?;
            return path.starts_with("github.com/go-jet/jet").then_some((path, true));
        }
        _ => return None,
    };
    if let Expr::Ident(id) = &*sel.x {
        if let Some(&obj) = info.uses.get(&id.id) {
            if let ObjectData::PkgName(name) = artifacts.objects.get(obj) {
                return Some((artifacts.packages.get(name.imported()).path(), false));
            }
        }
    }
    let mut typ = receiver_type(pass, &sel.x)?;
    // An alias is not looked through, as upstream does not.
    loop {
        match artifacts.types.get(typ) {
            TypeData::Pointer(p) => typ = p.elem(),
            TypeData::Named(named) => return Some((path_of(named.obj())?, true)),
            _ => return None,
        }
    }
}

/// `info.TypeOf`.
fn receiver_type(pass: &Pass<'_>, e: &Expr) -> Option<TypeId> {
    if let Some(tv) = pass.types_info()?.types.get(&e.id()) {
        return Some(tv.typ);
    }
    let Expr::Ident(id) = e else { return None };
    let objects = &pass.pkg().type_artifacts.as_ref()?.objects;
    code::object_of(pass, id)?.typ(objects)
}

/// The calls of a chain, from the last one made to the first.
fn chain(call: &CallExpr) -> impl Iterator<Item = &CallExpr> {
    std::iter::successors(Some(call), |call| match &*call.fun {
        Expr::SelectorExpr(sel) => match &*sel.x {
            Expr::CallExpr(inner) => Some(inner),
            _ => None,
        },
        _ => None,
    })
}

fn method(call: &CallExpr) -> &str {
    match &*call.fun {
        Expr::SelectorExpr(sel) => &sel.sel.name,
        _ => "",
    }
}

fn is_star(arg: &Expr) -> bool {
    string_literal(arg).is_some_and(|raw| trim_quotes(raw) == "*")
}

fn has_star(call: &CallExpr) -> bool {
    call.args.iter().any(is_star)
}

/// `SELECT *` in the literal as it is written.
fn is_select_star(arg: &Expr) -> bool {
    string_literal(arg).is_some_and(|raw| {
        raw.contains('*') && raw.chars().map(to_upper).collect::<String>().contains("SELECT *")
    })
}

fn has_select_star(call: &CallExpr) -> bool {
    call.args.iter().any(is_select_star)
}

fn squirrel(call: &CallExpr, found: &mut Found) {
    match method(call) {
        "Select" if call.args.is_empty() => found.add_if(
            true,
            "Squirrel Select() without columns defaults to SELECT * - add specific columns",
        ),
        "Select" => found.add_if(
            call.args.iter().filter_map(string_literal).any(|s| matches!(trim_quotes(s), "*" | "")),
            "Squirrel Select(\"*\") - explicitly specify columns",
        ),
        "Columns" | "Column" => {
            found.add_if(has_star(call), "Squirrel Columns(\"*\") - explicitly specify columns");
        }
        _ => {}
    }

    // The last `Select` seen is without columns, and nothing seen gave any.
    let mut empty_select = false;
    let mut has_columns = false;
    for call in chain(call) {
        match method(call) {
            "Select" => {
                empty_select = call.args.is_empty();
                has_columns |= !empty_select;
                found.add_if(
                    has_star(call),
                    "Squirrel Select(\"*\") in chain - specify columns explicitly",
                );
            }
            "Columns" | "Column" => {
                has_columns = true;
                found.add_if(
                    has_star(call),
                    "Squirrel Columns(\"*\") in chain - specify columns explicitly",
                );
            }
            "From" | "Where" | "Join" | "LeftJoin" | "RightJoin" | "InnerJoin" => found.add_if(
                empty_select && !has_columns,
                "Squirrel Select() without columns in chain defaults to SELECT *",
            ),
            _ => {}
        }
    }
}

fn gorm(call: &CallExpr, found: &mut Found) {
    match method(call) {
        // The first argument that is either decides.
        "Select" => match call.args.iter().find(|arg| is_star(arg) || is_select_star(arg)) {
            Some(arg) if is_star(arg) => {
                found.add_if(true, "GORM Select(\"*\") - explicitly specify columns");
            }
            Some(_) => found.add_if(
                true,
                "GORM Select() contains SELECT * - specify columns explicitly",
            ),
            None => {}
        },
        name @ ("Raw" | "Exec") => found.add_if(
            has_select_star(call),
            format!("GORM {name}() with SELECT * - specify columns explicitly"),
        ),
        _ => {}
    }

    let mut has_model = false;
    let mut has_select = false;
    for call in chain(call) {
        match method(call) {
            "Model" | "Table" => has_model = true,
            "Select" => {
                has_select = true;
                found.add_if(
                    has_star(call),
                    "GORM Select(\"*\") in chain - specify columns explicitly",
                );
            }
            "Find" | "First" | "Last" | "Take" | "Scan" => found.add_if(
                has_model && !has_select,
                "GORM Model() with Find/First without Select() defaults to SELECT *",
            ),
            _ => {}
        }
    }
}

fn sqlx(call: &CallExpr, found: &mut Found) {
    let name = method(call);
    let query = match name {
        "Select" | "Get" => 1,
        "Queryx" | "QueryRowx" | "MustExec" | "NamedExec" | "NamedQuery" => 0,
        _ => return,
    };
    found.add_if(
        call.args.get(query).is_some_and(is_select_star),
        format!("sqlx {name}() with SELECT * - specify columns explicitly"),
    );
}

fn ent(call: &CallExpr, found: &mut Found) {
    let mut has_query = false;
    let mut has_select = false;
    for call in chain(call) {
        match method(call) {
            "Query" => has_query = true,
            "Select" => has_select = true,
            "All" | "Only" | "OnlyX" | "First" | "FirstX" => found.add_if(
                has_query && !has_select,
                "ent Query() with All/Only without Select() fetches all columns - use Select() to specify columns",
            ),
            _ => {}
        }
    }
}

fn pgx(call: &CallExpr, found: &mut Found) {
    let name = method(call);
    if matches!(name, "Query" | "QueryRow" | "Exec" | "Prepare" | "QueryFunc") {
        found.add_if(
            call.args.get(1).is_some_and(is_select_star),
            format!("pgx {name}() with SELECT * - specify columns explicitly"),
        );
    }
}

fn bun(call: &CallExpr, found: &mut Found) {
    match method(call) {
        name @ ("ColumnExpr" | "Column") => {
            found.add_if(has_star(call), format!("bun {name}(\"*\") - explicitly specify columns"));
        }
        "NewRaw" | "Raw" => found.add_if(
            has_select_star(call),
            "bun Raw() with SELECT * - specify columns explicitly",
        ),
        _ => {}
    }

    let mut has_new_select = false;
    let mut has_column = false;
    for call in chain(call) {
        match method(call) {
            "NewSelect" => has_new_select = true,
            "Column" | "ColumnExpr" => {
                has_column = true;
                for arg in &call.args {
                    found.add_if(
                        is_star(arg),
                        "bun Column(\"*\") in chain - specify columns explicitly",
                    );
                }
            }
            "Scan" | "Exec" => found.add_if(
                has_new_select && !has_column,
                "bun NewSelect() with Scan/Exec without Column() defaults to SELECT *",
            ),
            _ => {}
        }
    }
}

fn sqlboiler(call: &CallExpr, found: &mut Found) {
    let Expr::SelectorExpr(sel) = &*call.fun else { return };
    match (sel.sel.name.as_str(), &*sel.x) {
        // By the name in the source, whatever it is of the library.
        ("Select", Expr::Ident(x)) => found.add_if(
            x.name == "qm" && has_star(call),
            "SQLBoiler qm.Select(\"*\") - explicitly specify columns",
        ),
        ("All" | "One", Expr::CallExpr(model)) => found.add_if(
            model.args.is_empty(),
            "SQLBoiler model().All() without qm.Select() defaults to SELECT *",
        ),
        _ => {}
    }
}

fn is_all_columns(arg: &Expr) -> bool {
    match arg {
        Expr::SelectorExpr(sel) => matches!(sel.sel.name.as_str(), "AllColumns" | "STAR"),
        Expr::CallExpr(call) => matches!(method(call), "AllColumns" | "Star"),
        Expr::Ident(id) => matches!(id.name.as_str(), "AllColumns" | "STAR"),
        _ => false,
    }
}

fn jet(call: &CallExpr, found: &mut Found) {
    match &*call.fun {
        Expr::Ident(id) => match id.name.as_str() {
            "SELECT" => found.add_if(
                call.args.iter().any(is_all_columns),
                "Jet SELECT with AllColumns/STAR - specify columns explicitly",
            ),
            "RawStatement" => found.add_if(
                has_select_star(call),
                "Jet RawStatement with SELECT * - specify columns explicitly",
            ),
            _ => {}
        },
        _ => match method(call) {
            "AllColumns" => found.add_if(
                true,
                "Jet AllColumns fetches all columns (SELECT *) - specify columns explicitly",
            ),
            "Star" => found.add_if(
                true,
                "Jet Star() - avoid SELECT * and specify columns explicitly",
            ),
            "RawStatement" | "Raw" => found.add_if(
                has_select_star(call),
                "Jet Raw/RawStatement with SELECT * - specify columns explicitly",
            ),
            _ => {}
        },
    }

    for call in chain(call) {
        for arg in &call.args {
            found.add_if(
                is_all_columns(arg),
                "Jet SELECT chain contains AllColumns/STAR - specify columns explicitly",
            );
        }
    }
}
