package signreq

import "log"

// --- a func value held in a local, called directly: lift makes the calls static.

func plainLocal(a int) int { return a * 2 }

func useLocal() int {
	p := plainLocal
	return p(8) + p(8) + p(8) + p(8)
}

func unusedLocal(a int, u string) int { return a * 2 }

func useUnusedLocal() int {
	p := unusedLocal
	return p(1, "x")
}

// --- two types with a method of the same name; only one is used as a value.

type pinned struct{}

func (pinned) handle(a int, u string) int { return a * 2 }

type free struct{}

func (free) handle(a int, u string) int { return a * 2 }

func register(f func(int, string) int) { _ = f }

func useSameName() {
	register(pinned{}.handle)
	_ = free{}.handle(1, "a")
}

// --- method called four times with a constant, plus once through a method expression.

type thunked struct{}

func (thunked) m(a int) int { return a + 1 }

func useThunk(t thunked) int {
	return t.m(1) + t.m(1) + t.m(1) + t.m(1) + thunked.m(t, 1)
}

// --- the same without the method expression: reported.

type direct struct{}

func (direct) m(a int) int { return a + 1 }

func useDirect(t direct) int {
	return t.m(1) + t.m(1) + t.m(1) + t.m(1)
}

// --- method value bound to a local, called four times with a constant.

type bound struct{}

func (bound) m(a int, u string) int { return a + 1 }

func useBound(t bound) int {
	f := t.m
	return f(1, "") + f(1, "") + f(1, "") + f(1, "")
}

// --- method value passed as an argument: pinned.

type boundArg struct{}

func (boundArg) m(a int, u string) int { return a + 1 }

func useBoundArg(t boundArg) { register(t.m) }

// --- method expression passed as an argument: pinned.

type thunkArg struct{}

func (thunkArg) m(a int, u string) int { return a + 1 }

func registerThunk(f func(thunkArg, int, string) int) { _ = f }

func useThunkArg() { registerThunk(thunkArg.m) }

// --- method expression stored in a local and called: not pinned.

type thunkLocal struct{}

func (thunkLocal) m(a int, u string) int { return a + 1 }

func useThunkLocal(t thunkLocal) int {
	f := thunkLocal.m
	return f(t, 1, "")
}

// --- each sign-required cause for a declared function.

func byCall(a int, u string) int { return a * 2 }

func useByCall() { register(byCall) }

func byPhiA(a int, u string) int { return a * 2 }
func byPhiB(a int, u string) int { return a + 1 }

func useByPhi(c bool) int {
	f := byPhiA
	if c {
		f = byPhiB
	}
	return f(1, "")
}

func byResult(a int, u string) int { return a * 2 }

func useByResult() func(int, string) int { return byResult }

type holder struct{ f func(int, string) int }

func byField(a int, u string) int { return a * 2 }

func useByField() holder { return holder{f: byField} }

func byFieldAssign(a int, u string) int { return a * 2 }

func useByFieldAssign(h *holder) { h.f = byFieldAssign }

func byElem(a int, u string) int { return a * 2 }

func useByElem() []func(int, string) int { return []func(int, string) int{byElem} }

func byGlobal(a int, u string) int { return a * 2 }

var global func(int, string) int

func useByGlobal() { global = byGlobal }

func byGlobalInit(a int, u string) int { return a * 2 }

var globalInit = byGlobalInit

func byMap(a int, u string) int { return a * 2 }

func useByMap(m map[string]func(int, string) int) { m["x"] = byMap }

func byChan(a int, u string) int { return a * 2 }

func useByChan(ch chan func(int, string) int) { ch <- byChan }

func bySelect(a int, u string) int { return a * 2 }

func useBySelect(ch chan func(int, string) int) {
	select {
	case ch <- bySelect:
	default:
	}
}

func byIface(a int, u string) int { return a * 2 }

func useByIface() any { return byIface }

func byPrint(a int, u string) int { return a * 2 }

func printAll(args ...any) { _ = args }

func useByPrint() { printAll(byPrint) }

type fnType func(int, string) int

func byConv(a int, u string) int { return a * 2 }

func useByConv() fnType { return fnType(byConv) }

func byPtr(a int, u string) int { return a * 2 }

func useByPtr(p *func(int, string) int) { *p = byPtr }

func byAddr(a int, u string) int { return a * 2 }

func useByAddr() *func(int, string) int {
	f := byAddr
	return &f
}

// --- captured by a closure and only called: not pinned.

func captured(a int, u string) int { return a * 2 }

func useCaptured() int {
	f := captured
	g := func() int { return f(1, "") }
	return g()
}

// --- captured, then reassigned to another func inside the closure: pinned.

func capturedA(a int, u string) int { return a * 2 }
func capturedB(a int, u string) int { return a + 1 }

func useCapturedReassign() int {
	f := capturedA
	g := func() { f = capturedB }
	g()
	return f(1, "")
}

// --- compared with nil only: not pinned.

func compared(a int, u string) int { return a * 2 }

func useCompared() bool {
	f := compared
	return f != nil
}

// --- direct calls only.

func directOnly(a int, u string) int { return a * 2 }

func useDirectOnly() int { return directOnly(1, "") + directOnly(2, "") }

// --- generic function instantiated as a value.

func gen[T any](a T, u string) T { m := map[int]T{0: a}; return m[0] }

func useGen() { register2(gen[int]) }

func register2(f func(int, string) int) { _ = f }

// --- pointer-receiver method value through an embedded field.

type inner struct{}

func (*inner) m(a int, u string) int { return a * 2 }

type outer struct{ *inner }

func useOuter(o outer) int {
	f := o.m
	return f(1, "")
}

// --- method value of a method also called with constants elsewhere.

type mixed struct{}

func (mixed) m(a int) int { return a * 3 }

func useMixed(t mixed) int {
	f := t.m
	return t.m(2) + t.m(2) + t.m(2) + f(2)
}

// --- a deferred and a go'd method value.

type deferred struct{}

func (deferred) m(a int, u string) { sink = a * 2 }

var sink int

func useDeferred(t deferred) {
	defer t.m(1, "")
	go t.m(2, "")
}

// ----- results -----

type myErr struct{}

func (myErr) Error() string { return "x" }

var errX error = myErr{}

// --- a single-result method taken as a value: the $bound body returns m(...)
// directly, which fixes m's results upstream.

type resBound struct{ n int }

func (r resBound) m(a int) error {
	if a > r.n {
		return nil
	}
	return nil
}

func useResBound(r resBound) error {
	f := r.m
	return f(1)
}

// --- the same method without a method value: "result 0 (error) is always nil".

type resDirect struct{ n int }

func (r resDirect) m(a int) error {
	if a > r.n {
		return nil
	}
	return nil
}

func useResDirect(r resDirect) error { return r.m(r.n * 2) }

// --- two results through a thunk.

type resThunk struct{ n int }

func (r resThunk) m(a int) (int, error) {
	if a > r.n {
		return a * 2, nil
	}
	return a * 3, nil
}

func useResThunk(r resThunk) (int, error) {
	f := resThunk.m
	return f(r, r.n*2)
}

// --- results never used, with a method value elsewhere.

type resUnused struct{ n int }

func (r resUnused) m(a int) int {
	r.n += a
	return r.n * 2
}

func useResUnused(r resUnused) {
	r.m(1)
	r.m(2)
	f := r.m
	f(3)
}

// --- interface method value: no static callee, pins nothing.

type iface interface{ m(a int, u string) int }

type viaIface struct{}

func (viaIface) m(a int, u string) int { return a * 2 }

func useViaIface(i iface) int {
	f := i.m
	return f(1, "")
}

func makeIface() iface { return viaIface{} }

// --- generic method value.

type genRecv[T any] struct{ v T }

func (g genRecv[T]) m(a int, u string) int { return a * len([]T{g.v}) }

func useGenRecv(g genRecv[string]) int {
	f := g.m
	return f(1, "")
}

func useGenRecvArg(g genRecv[int]) { register(g.m) }

// --- pointer method expression of a value method.

type ptrThunk struct{ n int }

func (p ptrThunk) m(a int, u string) int { return a * p.n }

func usePtrThunk(p *ptrThunk) int {
	f := (*ptrThunk).m
	return f(p, 1, "")
}

// --- method value captured by a closure and called there.

type capBound struct{ n int }

func (c capBound) m(a int, u string) int { return a * c.n }

func useCapBound(c capBound) int {
	f := c.m
	g := func() int { return f(1, "") }
	return g()
}

// --- method value only taken in unreachable code.

type deadBound struct{ n int }

func (d deadBound) m(a int, u string) int { return a * d.n }

func useDeadBound(d deadBound) {
	panic("x")
	register(d.m)
}

// --- a method value of a method that returns its result unchanged from another call.

type fwd struct{ n int }

func (f fwd) m(a int) (int, error) {
	if a > f.n {
		return 0, errX
	}
	return a * 2, nil
}

func useFwd(f fwd) (int, error) {
	g := f.m
	n, err := g(4)
	return n + 1, err
}

// ----- more shapes -----

// --- a declared iterator used in range-over-func: called statically.

func seqFn(yield func(int) bool) {
	for i := range 3 {
		if !yield(i * 2) {
			return
		}
	}
}

func seqUnused(yield func(int) bool, u string) {
	for i := range 3 {
		if !yield(i * 2) {
			return
		}
	}
}

func useSeq() int {
	n := 0
	for v := range seqFn {
		n += v
	}
	for v := range func(y func(int) bool) { seqUnused(y, "") } {
		n += v
	}
	return n
}

// --- variadic and append.

func byVariadic(a int, u string) int { return a * 2 }

func registerAll(fs ...func(int, string) int) { _ = fs }

func useByVariadic() { registerAll(byVariadic) }

func byAppend(a int, u string) int { return a * 2 }

func useByAppend(list []func(int, string) int) []func(int, string) int {
	return append(list, byAppend)
}

// --- handed to a generic function.

func byGeneric(a int, u string) int { return a * 2 }

func apply[F any](f F) F { return f }

func useByGeneric() { _ = apply(byGeneric) }

// --- a promoted method through a method expression and a method value.

type base struct{ n int }

func (b base) m(a int, u string) int { return a * b.n }

type derived struct{ base }

func useDerived(d derived) int {
	f := derived.m
	g := d.m
	return f(d, 1, "") + g(2, "")
}

type base2 struct{ n int }

func (b base2) m(a int, u string) int { return a * b.n }

type derived2 struct{ base2 }

func useDerived2(d derived2) { register(d.m) }

// --- a declared func assigned to a local, then that local copied and passed.

func copied(a int, u string) int { return a * 2 }

func useCopied() {
	f := copied
	g := f
	register(g)
}

// --- a declared func assigned in a loop phi.

func loopA(a int, u string) int { return a * 2 }

func useLoop(n int) int {
	f := loopA
	s := 0
	for i := 0; i < n; i++ {
		s += f(i, "")
	}
	return s
}

// --- a func value compared, then called four times with a constant.

func cmpConst(a int) int { return a * 7 }

func useCmpConst() int {
	f := cmpConst
	if f == nil {
		return 0
	}
	return f(3) + f(3) + f(3) + f(3)
}

// --- a bound method stored into a struct field.

type fieldBound struct{ n int }

func (b fieldBound) m(a int, u string) int { return a * b.n }

func useFieldBound(b fieldBound) holder { return holder{f: b.m} }

// --- a method expression stored into a global.

type globalThunk struct{ n int }

func (b globalThunk) m(a int, u string) int { return a * b.n }

var gThunk = globalThunk.m

// ----- results through a method value: the $bound body returns m(...) -----
type rb struct{ n int }

func (r rb) m(a int) *int {
	if a > r.n {
		return nil
	}
	return nil
}

func useRb(r rb) *int {
	f := r.m
	return f(r.n * 2)
}

type rd struct{ n int }

func (r rd) m(a int) *int {
	if a > r.n {
		return nil
	}
	return nil
}

func useRd(r rd) *int { return r.m(r.n * 2) }

type rt struct{ n int }

func (r rt) m(a int) (*int, error) {
	if a > r.n {
		return nil, nil
	}
	return nil, nil
}

func useRt(r rt) {
	f := rt.m
	_, _ = f(r, r.n*2)
}

type ru struct{ n int }

func (r ru) m(a int) (int, *int) {
	r.n += a
	return r.n * 2, &r.n
}

func useRu(r ru) {
	r.m(1)
	r.m(2)
	f := r.m
	f(3)
}

type ru2 struct{ n int }

func (r ru2) m(a int) (int, *int) {
	r.n += a
	return r.n * 2, &r.n
}

func useRu2(r ru2) {
	r.m(1)
	r.m(2)
	r.m(3)
}

// ----- generic instances stored in struct fields: the instances are pinned, not inMod -----

type gReq interface{ Set(string) }

type gOpts[T any] struct{ In func(string, T) (T, error) }

func inMod[T gReq](s string, in T) (T, error) {
	in.Set(s)
	return in, nil
}

type ga struct{}

func (*ga) Set(string) {}

type gb struct{}

func (*gb) Set(string) {}

func useInMod() (gOpts[*ga], gOpts[*gb]) {
	return gOpts[*ga]{In: inMod[*ga]}, gOpts[*gb]{In: inMod[*gb]}
}

// ----- wrappers taken only in unreachable code: upstream never walks their bodies -----

func registerInt(f func(int) int) { _ = f }

type dw struct{ n int }

func (d dw) m(a int) int { return a * d.n }

func useDW(t dw) int { return t.m(1) + t.m(1) + t.m(1) + t.m(1) }

func useDWDead(t dw) {
	panic("x")
	registerInt(t.m)
}

type dt struct{ n int }

func (d dt) m(a int) int { return a * d.n }

func useDT(t dt) int { return t.m(1) + t.m(1) + t.m(1) + t.m(1) }

func useDTDead(t dt) int {
	panic("x")
	return dt.m(t, 2)
}

type dl struct{ n int }

func (d dl) m(a int) int { return a * d.n }

func useDL(t dl) int { return t.m(1) + t.m(1) + t.m(1) + t.m(1) }

func useDLDead(t dl) {
	log.Fatal("x")
	registerInt(t.m)
}

// A literal written in dead code is a live function upstream: its t.m pins m.
type dk struct{ n int }

func (d dk) m(a int) int { return a * d.n }

func useDK(t dk) int { return t.m(1) + t.m(1) + t.m(1) + t.m(1) }

func useDKDead(t dk) {
	panic("x")
	_ = func() { registerInt(t.m) }
}

// A bound value called with a constant next to direct calls: the $bound body
// is a fifth, non-constant call site.
type db struct{ n int }

func (d db) m(a int) int { return a * d.n }

func useDB(t db) int {
	f := t.m
	return f(1) + t.m(1) + t.m(1) + t.m(1)
}

// Pinned only after a call that never returns: go/ssa deletes the block.
func plainNR(a int, u string) int { return a * 2 }

func useNR() {
	log.Fatal("x")
	register(plainNR)
}

type nr struct{ n int }

func (d nr) m(a int, u string) int { return a * d.n }

func useNR2(t nr) {
	log.Fatal("x")
	register(t.m)
}
