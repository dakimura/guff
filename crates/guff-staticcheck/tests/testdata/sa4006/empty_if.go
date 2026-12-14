// An `if` whose arms are both empty threads into a lone `Jump` in the IR
// (`optimizeBlocks`), so the value its condition reads has no referrer left —
// but only the last test the condition emits: `!x` swaps the targets, `&&` /
// `||` recurse into the right operand, and the left operand's block keeps the
// right one's DebugRef, so it is not threaded. Anything but a bare ident in
// that last slot (`n == 1`) leaves an instruction that still reads the value.
package main

func f() (int, bool) { return 1, true }

// A: bare ident, empty body.
func a(i interface{}) {
	if _, ok := i.(int); ok {
	}
}

// B: assigned on its own line, then empty if.
func b() {
	_, ok := f()
	if ok {
	}
}

// C: negated condition.
func c() {
	_, ok := f()
	if !ok {
	}
}

// D: empty then and empty else.
func d() {
	_, ok := f()
	if ok {
	} else {
	}
}

// E: parenthesized.
func e() {
	_, ok := f()
	if (ok) {
	}
}

// F: && of two bare idents.
func g() {
	_, ok := f()
	_, ok2 := f()
	if ok && ok2 {
	}
}

// G: body with only an empty block.
func h() {
	_, ok := f()
	if ok {
		{
		}
	}
}

// H: body with an empty statement.
func k() {
	_, ok := f()
	if ok {
		;
	}
}

// I: non-empty body (control).
func l() int {
	_, ok := f()
	if ok {
		return 1
	}
	return 0
}

// J: else-if chain with empty arms.
func m(y bool) {
	_, ok := f()
	if ok {
	} else if y {
	}
}

// K: single-value assignment, empty if.
func n() {
	ok := g2()
	if ok {
	}
}

func g2() bool { return true }

// L: empty if then used later.
func o() bool {
	_, ok := f()
	if ok {
	}
	return ok
}

// M: empty if inside loop, ok redefined.
func q() {
	for i := 0; i < 3; i++ {
		_, ok := f()
		if ok {
		}
	}
}

// N: ok || ok2
func r() {
	_, ok := f()
	_, ok2 := f()
	if ok || ok2 {
	}
}

// O: empty else only (then non-empty).
func s() int {
	_, ok := f()
	if ok {
		return 1
	} else {
	}
	return 0
}

// P: else block empty, then empty, with init stmt.
func t(i interface{}) {
	if _, ok := i.(int); ok {
	} else {
	}
}

// Q: comparison condition.
func u() {
	n, _ := f()
	if n == 1 {
	}
}

// Arms that compile to nothing besides `;`: const / type declarations,
// `var _ T`, and an `if` on a constant. A constant operand leaves no DebugRef,
// so `ok && debug` is threaded down to `ok`. `var x T` is not nothing — its
// Alloc is only lifted after the blocks were optimized.

const debug = false

func a1() {
	_, ok := f()
	if ok && debug {
	}
}

func a2() {
	_, ok := f()
	if ok {
	} else if false {
	}
}

func a3() {
	_, ok := f()
	if ok {
		if debug {
		}
	}
}

func a4() {
	_, ok := f()
	if ok {
		const c = 1
	}
}

func a5() {
	_, ok := f()
	if ok {
		type T int
	}
}

func a6() {
	_, ok := f()
	if ok {
		var _ int
	}
}

func a7() {
	_, ok := f()
	if ok && true {
	}
}

func a9() {
	_, ok := f()
	if ok {
		var x int
		_ = x
	}
}
