package main

// SA4006 on a value produced by a conversion. staticcheck asks
// `fn.ValueForExpr(rhs)` and reports it when nothing reads it, whatever the
// instruction is: a ChangeType (`MyInt(i)`, `MySlice(y)`, `(*MyInt)(p)`), a
// MakeInterface (`any(i)`), a ChangeInterface (`interface{}(e)`) or a
// Convert (`string(b)`). guff skipped the first two kinds, so 9 of these 13
// went unreported. `var v interface{} = y` is a ValueSpec, which SA4006 does
// not walk.
//
// The parenthesised conversions (`(G)(i)`, and the function-local `(L)(i)`)
// are here because guff-types did not record the `T` inside `(T)` in
// Info.Types, so the SSA builder took `(T)(x)` for a call of a nil function.

type MySlice []int

type MyInt int

func S1(y []int) MySlice {
	v := MySlice(y)
	v = nil
	return v
}

func S2(y []int) interface{} {
	var v interface{} = y
	v = nil
	return v
}

func S3(b []byte) string {
	v := string(b)
	v = ""
	return v
}

func S4(i int) MyInt {
	v := MyInt(i)
	v = 1
	return v
}

func S5(i int) MyInt {
	v := MyInt(i)
	v = MyInt(2)
	return v
}

func S6(y []int) MySlice {
	v := MySlice(y)
	v = MySlice{}
	return v
}

func S7(y []int) interface{} {
	v := interface{}(y)
	v = 1
	return v
}

func S8(p *int) *MyInt {
	v := (*MyInt)(p)
	v = nil
	return v
}

func S9(i int) MyInt {
	v := MyInt(i + 1)
	v = 1
	return v
}

func S10(s string) []byte {
	v := []byte(s)
	v = nil
	return v
}

func S11(e error) interface{} {
	v := interface{}(e)
	v = nil
	return v
}

func S12(i int) any {
	v := any(i)
	v = nil
	return v
}

func S13(y MyInt) int {
	v := int(y)
	v = 3
	return v
}

type G int

func parenNamed(i int) G {
	g := (G)(i)
	g = (G)(1)
	return g
}

func plainNamed(i int) G {
	g := G(i)
	g = G(1)
	return g
}

func parenConvert(i int64) G {
	g := (G)(i)
	g = 1
	return g
}

func parenIdentical(i int) int {
	g := (int)(i)
	g = 1
	return g
}

func parenLocal(i int) int {
	type L int
	x := (L)(i)
	x = (L)(2)
	return int(x)
}

func parenLocalUsed(i int) int {
	type L int
	x := (L)(i)
	return int(x)
}

// A conversion of a *constant* to a non-interface type is folded into a new
// constant before any ChangeType is considered (go/ssa, honnef go/ir:
// the constant branch precedes `case changeType`), so these values are
// constants and SA4006 skips them — except K6, whose first value is a
// ChangeType of the parameter.
type T struct{ n int }

type U T

const ci int = 5

func k1() MySlice {
	v := MySlice([]int(nil))
	v = MySlice{}
	return v
}

func k2() *MyInt {
	p := (*MyInt)((*int)(nil))
	p = new(MyInt)
	return p
}

func k3() MyInt {
	v := MyInt(ci)
	v = 2
	return v
}

func k4() MySlice {
	v := (MySlice)([]int(nil))
	v = MySlice{}
	return v
}

func k5() map[string]int {
	type M map[string]int
	v := M(map[string]int(nil))
	v = M{}
	return v
}

func k6(i int) MyInt {
	v := MyInt(i)
	v = MyInt(ci)
	return v
}
