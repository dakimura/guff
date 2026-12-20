// Methods of a generic type reached through an instance's method set. Under
// buildssa (no InstantiateGenerics) ssautil.AllFunctions makes each method of a
// boxed instance `G[int]` an instantiation wrapper `return (G[T]).m(recv, …)`:
// a non-constant call site of the origin, which also fixes its results unless
// a result's type mentions T (the wrapper then coerces it). A direct call
// `S[int]{}.m()` goes through the same wrapper.

package instboxed

// boxed by value
type g[T any] struct{ v T }

func (x g[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

var sinkA any = g[int]{}

// pointer receiver, boxed pointer
type h[T any] struct{ v T }

func (x *h[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func boxH() any { return &h[int]{} }

// embedded in a boxed struct
type e[T any] struct{ v T }

func (x e[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

type outer struct{ e[string] }

func boxOuter() any { return outer{} }

// not boxed: control
type nb[T any] struct{ v T }

func (x nb[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func useNB() { _ = nb[int]{} }

// two type args
type two[K comparable, V any] struct{ m map[K]V }

func (x two[K, V]) helper(n int) error {
	println(x.m, n)
	return nil
}

func boxTwo() any { return two[string, int]{} }

// nested instance
type nest[T any] struct{ v T }

func (x nest[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func boxNest() any { return nest[nest[int]]{} }

// self-referential
type self[T any] struct{ next *self[T] }

func (x self[T]) helper(n int) error {
	println(x.next, n)
	return nil
}

func boxSelf() any { return self[int]{} }

// result sometimes non-nil: should not report
var errOk error

type ok[T any] struct{ v T }

func (x ok[T]) helper(n int) error {
	println(x.v)
	if n > 0 {
		return errOk
	}
	return nil
}

func boxOk() any { return ok[int]{} }

// always receives constant via direct call and boxed
type rc[T any] struct{ v T }

func (x rc[T]) helper(n int) int {
	println(x.v)
	return n
}

func callRC() {
	var r rc[int]
	_ = r.helper(1)
	_ = r.helper(1)
}

func boxRC() any { return rc[int]{} }

// never boxed, but called
type rcn[T any] struct{ v T }

func (x rcn[T]) helper(n int) int {
	println(x.v)
	return n
}

func callRCN() {
	var r rcn[int]
	_ = r.helper(1)
	_ = r.helper(1)
}

// result mentions T: the wrapper coerces it, so the result is not fixed
type sl[T any] struct{ v T }

func (x sl[T]) items(n int) []T {
	_ = x.v
	println(n)
	return nil
}

func boxSl() any { return sl[int]{} }

// same, not boxed
type sln[T any] struct{ v T }

func (x sln[T]) items(n int) []T {
	_ = x.v
	println(n)
	return nil
}

func useSln() { _ = sln[int]{}.items(1) }

// two results, no coercion: fixed
type mr[T any] struct{ v T }

func (x mr[T]) two(n int) (int, error) {
	_ = x.v
	println(n)
	return n, nil
}

func boxMr() any { return mr[int]{} }

// two results, one coerced: not fixed
type mc[T any] struct{ v T }

func (x mc[T]) two(n int) (T, error) {
	println(n)
	return x.v, nil
}

func boxMc() any { return mc[int]{} }

// called from generic code with a constant, results ignored: boxed
type cc[T any] struct{ v T }

func (x cc[T]) k(n int) int {
	_ = x.v
	println(n)
	return n + 1
}

func (x cc[T]) caller() {
	x.k(1)
	x.k(1)
	x.k(1)
	x.k(1)
}

func boxCC() any { return cc[int]{} }

// same, not boxed
type ccn[T any] struct{ v T }

func (x ccn[T]) k(n int) int {
	_ = x.v
	println(n)
	return n + 1
}

func (x ccn[T]) caller() {
	x.k(1)
	x.k(1)
	x.k(1)
	x.k(1)
}

func useCCN() { ccn[int]{}.caller() }

// exported type embedding an instance: the exported type hack
type inner2[T any] struct{ v T }

func (x inner2[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

type Pub struct{ inner2[int] }

// boxed via pointer only, value receiver method
type pv[T any] struct{ v T }

func (x pv[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func boxPv() any { return &pv[int]{} }

// instance only as a field of a boxed struct
type fld[T any] struct{ v T }

func (x fld[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

type holder struct{ f fld[int] }

func boxHolder() any { return holder{} }

// variadic param
type va[T any] struct{ v T }

func (x va[T]) vv(xs ...int) {
	_ = x.v
	println(len(xs))
}

func (x va[T]) caller() {
	x.vv()
	x.vv()
	x.vv()
	x.vv()
}

func boxVa() any { return va[int]{} }

// direct calls of instance methods (no boxing)

func gs[T any](n int) []T {
	println(n)
	return nil
}

func useGs() { _ = gs[int](1) }

type dsln[T any] struct{ v T }

func (x dsln[T]) items(n int) []T {
	_ = x.v
	println(n)
	return nil
}

func useDsln() { _ = dsln[int]{}.items(1) }

type slp[T any] struct{ v T }

func (x *slp[T]) items(n int) []T {
	_ = x.v
	println(n)
	return nil
}

func useSlp() { _ = (&slp[int]{}).items(1) }

type sle[T any] struct{ v T }

func (x sle[T]) items(n int) (T, error) {
	println(n)
	return x.v, nil
}

func useSle() { _, _ = sle[int]{}.items(1) }

// boxed in a generic body (G[T] is no runtime type upstream), a type argument
// nothing mentions, a promoted method an outer method shadows, a generic
// alias result, a method with its own type parameters

// 1: boxed inside a generic body only
type g1[T any] struct{ v T }

func (x g1[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func mk[T any]() any { return g1[T]{} }

func use1() { _ = mk[int]() }

// 1b: boxed inside generic body via pointer
type g1b[T any] struct{ v T }

func (x *g1b[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func mkb[T any]() any { return &g1b[T]{} }

func use1b() { _ = mkb[int]() }

// 2: type argument of a boxed instance, never mentioned
type x2[T any] struct{ v T }

func (x x2[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

func useX() { _ = x2[int]{} }

type gen2[T any] struct{}

var sink2 any = gen2[x2[int]]{}

// 4: shadowed promoted method
type inner4[T any] struct{ v T }

func (x inner4[T]) helper(n int) error {
	_ = x.v
	println(n)
	return nil
}

type Pub4 struct{ inner4[int] }

func (Pub4) helper(n int) error {
	println(n)
	return nil
}

// 5: generic alias result
type al[T any] = int

type g5[T any] struct{ v T }

func (x g5[T]) get(n int) al[T] {
	_ = x.v
	println(n)
	return 0
}

func (x g5[T]) err(n int) (al[T], error) {
	_ = x.v
	println(n)
	return n, nil
}

var sink5 any = g5[int]{}

// 3: generic method (go1.27) on a boxed instance
type g3[T any] struct{ v T }

func (x g3[T]) conv[U any](n int) error {
	_ = x.v
	println(n)
	return nil
}

func (x g3[T]) plain(n int) error {
	_ = x.v
	println(n)
	return nil
}

var sink3 any = g3[int]{}
