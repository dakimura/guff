//! go1.27 `singleIndex` (`go/types/index.go`): the parser accepts several
//! indices whenever the ones after the first parse as types, so `s[i, j]`
//! reaches ordinary indexing as an `IndexListExpr`. go/types reports
//! "invalid operation: more than one index" at the second index, never
//! evaluates it (no `undefined`, and a variable used only there is unused),
//! and goes on indexing with the first. Shapes: slice / array / pointer to
//! array / string / map / type-parameter operands, three indices, undefined
//! first or second index, non-indexable operands (`cannot index`, all indices
//! used), generic function and type instantiation, assignment / address /
//! composite-literal positions, out-of-bounds first index, a non-type-checked
//! second index, call targets (`fs[0, i]()`, `m["a", k]()`), built-ins (`len[int, string]`,
//! reported) and an operand of invalid type (not reported). Expected lines are go1.27.1's
//! go/types output, in its order. (Call arguments are left out: go1.27 reports
//! an error inside one twice, and guff once — a separate difference.)

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

type T[A, B any] struct{}

func g[A, B any]() {}


const one = 1
const k = "a"

func _(s []int, arr [3]int, pa *[3]int, str string, m map[int]int, n int, v int, i, j int) {
	_ = s[1, i]
	_ = arr[i, j]
	_ = pa[0, j]
	_ = str[i, j]
	_ = m[i, j]
	_ = s[i, j, v]
	_ = s[i, undef]
	_ = s[undef, j]
	_ = n[i, j]
	_ = n[i, undef]
	_ = g[int, string]
	_ = T[int, string]{}
	s[i, j] = v
	_ = &s[i, j]
	_ = []int{s[i, j]}
	_ = s[5:][i, j]
	_ = arr[5, j]
	_ = s[i, []int]
	_ = m[j, str]
	_ = s[i, int]
}

func _[P ~[]int | ~[2]int, Q ~map[int]string](x P, q Q, i, j int) {
	_ = x[0, i]
	_ = q[0, i]
}

func _(f func(int) int, s []func() int, m map[string]func(), i, j int) {
	_ = s[0, i]()
	m["a", k]()
	f[0, i](2)
	_ = arr10[20, one]
}

func _(s []int) {
	unused := 0
	_ = s[0, unused]
}

var arr10 [10]int

func _(s []int, i, j int) {
	_ = len[int, string]
	len[int, string](s)
	_ = len[int]
	_ = cap[i, j]
	var bad undefT2
	_ = bad[i, j]
}
"#;

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
}

#[test]
fn multiple_indices_report_more_than_one_index() {
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(&fset, "p.go", SRC)]);
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    let want = [
        "12:11: invalid operation: more than one index",
        "13:13: invalid operation: more than one index",
        "14:12: invalid operation: more than one index",
        "15:13: invalid operation: more than one index",
        "16:11: invalid operation: more than one index",
        "17:11: invalid operation: more than one index",
        "18:11: invalid operation: more than one index",
        "19:15: invalid operation: more than one index",
        "19:8: undefined: undef",
        "20:6: cannot index n (variable of type int)",
        "21:6: cannot index n (variable of type int)",
        "21:11: undefined: undef",
        "24:7: invalid operation: more than one index",
        "25:12: invalid operation: more than one index",
        "26:17: invalid operation: more than one index",
        "27:15: invalid operation: more than one index",
        "28:13: invalid operation: more than one index",
        "28:10: invalid argument: index 5 out of bounds [0:3]",
        "29:11: invalid operation: more than one index",
        "30:11: invalid operation: more than one index",
        "31:11: invalid operation: more than one index",
        "35:11: invalid operation: more than one index",
        "36:11: invalid operation: more than one index",
        "40:11: invalid operation: more than one index",
        "41:9: invalid operation: more than one index",
        "42:2: cannot index f (variable of type func(int) int)",
        "43:16: invalid operation: more than one index",
        "43:12: invalid argument: index 20 out of bounds [0:10]",
        "48:11: invalid operation: more than one index",
        "47:2: declared and not used: unused",
        "54:6: cannot index len (built-in)",
        "55:2: cannot index len (built-in)",
        "56:6: cannot index len (built-in)",
        "57:6: cannot index cap (built-in)",
        "58:10: undefined: undefT2",
    ];
    assert_eq!(got, want);
}
