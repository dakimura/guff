// Package blankstore: SA4017 on functions whose only "work" is a store to the
// blank identifier. honnef's IR keeps `_ = x` as a BlankStore, which
// irutil.IsStub does not allow, so such a function is not a stub and may be
// pure; go/ssa (and guff-ssa) drops the store. Every call in Use is ignored on
// purpose; the expected set is golangci-lint's answer.
package blankstore

type T struct{ a int }

func g(y int) int         { return y + 1 }
func g2() (int, int)      { return 1, 2 }
func base(x int) int      { return x + 1 }
func stub(x int) int      { return 0 }
func stubPtr(x int) *T    { return &T{} }
func stubIface(x int) any { return 1 }
func id(x int) int        { return x }
func id2(x int) (int, int) {
	return x, 0
}
func named(x int) (r int) { return }

// Stores to the blank identifier.
func assign(x int) int         { _ = x; return 0 }
func assignCall(x int) int     { _ = g(x); return 0 }
func assignTuple(x int) int    { _, _ = g2(); return 0 }
func assignPair(x int) int     { _, _ = x, 0; return 0 }
func assignConv(x int) int     { _ = int64(x); return 0 }
func assignParam(x int) int    { _ = x; return x }
func assignDefine(x int) int   { a, _ := 0, x; return a }
func varBlank(x int) int       { var _ = x; return 0 }
func varTyped(x int) int       { var _ int = x; return 0 }
func varPair(x int) int        { var _, a = x, 0; return a }
func varTuple(x int) int       { var _, _ = g2(); return 0 }
func constBlank(x int) int     { const _ = 1; return 0 }
func generic[V any](x int) int { _ = x; return 0 }
func inIf(x int) int {
	if x > 0 {
		_ = x
	}
	return 0
}

// Only a nested literal stores to `_`: the outer function is judged alone.
func inLit(x int) int {
	f := func() { _ = x }
	_ = f
	return 0
}
func inCalledLit(x int) int {
	func() { _ = x }()
	return 0
}

// Unreachable stores: honnef drops the block.
func afterReturn(x int) int { return 0; _ = x; return 1 }
func afterGoto(x int) int {
	goto L
	_ = x
L:
	return 0
}
func afterLabel(x int) int {
	goto L
	return 1
L:
	_ = x
	return 0
}
func afterBreak(x int) int {
	for {
		break
		_ = x
	}
	return 0
}
func afterNested(x int) int {
	{
		return 0
	}
	_ = x
	return 1
}
func afterPanic(x int) int {
	panic(0)
	_ = x
	return 0
}

func Use() {
	base(1)
	stub(1)
	stubPtr(1)
	stubIface(1)
	id(1)
	id2(1)
	named(1)
	assign(1)
	assignCall(1)
	assignTuple(1)
	assignPair(1)
	assignConv(1)
	assignParam(1)
	assignDefine(1)
	varBlank(1)
	varTyped(1)
	varPair(1)
	varTuple(1)
	constBlank(1)
	generic[int](1)
	inIf(1)
	inLit(1)
	inCalledLit(1)
	afterReturn(1)
	afterGoto(1)
	afterLabel(1)
	afterBreak(1)
	afterNested(1)
	// Last: nothing after a call that cannot return is reachable.
	afterPanic(1)
}
