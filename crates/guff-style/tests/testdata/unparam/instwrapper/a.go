// Generic functions and methods are called through go/ssa's instantiation
// wrappers (`g[int]`), whose body `return g(params…)` fixes the origin's results
// and is a non-constant call site — when ssautil.AllFunctions reaches it.

package instwrapper

import "errors"

// direct call: wrapper returns origin's result
func gcheck[T any](a, b T) error {
	println(a, b)
	return nil
}

func Use() { _ = gcheck(1, 2) }

// always receives via instance: wrapper's call is non-constant
func grecv[T any](a T, n int) {
	println(a, n)
}

func Use1() {
	grecv(1, 5)
	grecv("x", 5)
	grecv(2.0, 5)
	grecv(true, 5)
}

// unused param of a generic func
func gunused[T any](a T, n int) {
	println(a)
}

func Use1b() { gunused(1, 3); gunused(2, 4) }

// value use
var fv = gc2[int]

func gc2[T any](a T) error {
	println(a)
	return nil
}

// generic method called on instance
type S[T any] struct{ v T }

func (s S[T]) m() error {
	println(s.v)
	return nil
}

func (s S[T]) recv(n int) { println(s.v, n) }

func Use4() {
	_ = S[int]{}.m()
	S[int]{}.recv(7)
	S[string]{}.recv(7)
	S[bool]{}.recv(7)
	S[byte]{}.recv(7)
}

// generic called only from generic code with its own T
func inner[T any](x T) error {
	println(x)
	return nil
}

func outer[T any](x T) {
	_ = inner(x)
}

func Use5() { outer(1) }

// non-generic control
func plain(a int) error {
	println(a)
	return nil
}

func Use6() { _ = plain(1); _ = plain(2) }

// generic never called
func neverCalled[T any](x T) error {
	println(x)
	return errors.New("")
}

// generic with two results, always nil err
func two[T any](x T) (T, error) {
	return x, nil
}

func Use7() { _, _ = two(1) }

// generic called only in dead code after panic
func deadOnly[T any](x T) error {
	println(x)
	return nil
}

func Use8() {
	panic("x")
	_ = deadOnly(1)
}

// generic called from an unexported unreached method
type hidden struct{}

func (hidden) run() { _ = viaHidden(1) }

func viaHidden[T any](x T) error {
	println(x)
	return nil
}

// explicit instantiation call
func expl[T any](x int) error {
	println(x)
	return nil
}

func Use9() { _ = expl[int](1); _ = expl[string](1); _ = expl[bool](1); _ = expl[byte](1) }
