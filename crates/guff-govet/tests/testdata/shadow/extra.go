package a

import (
	"errors"
	"fmt"
)

var pkgVar int

const typedConst int = 1

const untypedConst = 1

func helper() {}

type R struct{ n int }

type S struct{ f interface{} }

// Plain assignment is not a declaration.
func plainAssign() {
	x := 1
	if true {
		x = 2
	}
	_ = x
}

// Shadowing a package-level variable that is used later in the package.
func shadowsPkgVar() {
	pkgVar := 2
	_ = pkgVar
}

func usesPkgVar() int { return pkgVar }

// A parameter.
func param(x int) {
	if true {
		x := 2
		_ = x
	}
	_ = x
}

// A method receiver.
func (r R) recv() int {
	if true {
		r := R{n: 1}
		_ = r
	}
	return r.n
}

// Not mentioned after the shadowing declaration: quiet unless strict.
func notMentionedAfter() {
	y := 1
	_ = y
	if true {
		y := 2
		_ = y
	}
}

// Different types are deliberate.
func differentTypes() {
	z := 1
	if true {
		z := "s"
		_ = z
	}
	_ = z
}

// Structurally identical composite types (distinct type expressions).
func composite() {
	var s []int
	var m map[string]struct{ a int }
	var e interface{ M() }
	var fn func(int) error
	if true {
		s := []int{}
		var m map[string]struct{ a int }
		var e interface{ M() }
		fn := func(int) error { return nil }
		_, _, _, _ = s, m, e, fn
	}
	_, _, _, _ = s, m, e, fn
}

// Universe identifiers may be shadowed freely.
func universe() {
	len := 3
	true := false
	_, _ = len, true
}

// A typed constant has an identical type; an untyped one does not.
func constants() {
	if true {
		typedConst := 2
		untypedConst := 2
		_, _ = typedConst, untypedConst
	}
	_, _ = typedConst, untypedConst
}

// A function declaration's signature is identical to a func literal's.
func funcShadow() {
	helper := func() {}
	helper()
}

func callsHelper() { helper() }

// An import name has no type and is never identical.
func importName() {
	fmt := 1
	_ = fmt
}

func useFmt() { fmt.Println(errors.New("x")) }

// Idiomatic short redeclarations, pairwise.
func idiomatic(a, b int, c interface{}, s S) {
	if true {
		a, b := a, b
		_, _ = a, b
	}
	if true {
		a, c := a, c.(int)
		_, _ = a, c
	}
	if true {
		// Not idiomatic: b is not the same name.
		a, d := b, 1
		_, _ = a, d
	}
	if true {
		// Type assertion on a non-identifier counts as idiomatic.
		c := s.f.(interface{})
		_ = c
	}
	if true {
		// Different lengths are not idiomatic.
		a, b := two()
		_, _ = a, b
	}
	_, _, _ = a, b, c
}

func two() (int, int) { return 1, 2 }

// var specs: the first idiomatic spec ends the whole GenDecl.
func varSpecs(a, b int) {
	if true {
		var a, b = a, b
		_, _ = a, b
	}
	if true {
		var (
			a = a
			b = 3
		)
		_, _ = a, b
	}
	if true {
		var (
			b = 3
			a = a
		)
		_, _ = a, b
	}
	if true {
		var a int
		_ = a
	}
	_, _ = a, b
}

// for init and select comm clauses are assignments; range is not.
func loops(xs []int, ch chan int) {
	i := 0
	v := 0
	for i := 0; i < 3; i++ {
		_ = i
	}
	for _, v := range xs {
		_ = v
	}
	select {
	case v := <-ch:
		_ = v
	default:
	}
	_, _ = i, v
}

// A variable inside a function literal shadowing the enclosing function's.
func funcLit() {
	n := 1
	f := func() {
		n := 2
		_ = n
	}
	f()
	_ = n
}

// A generic parameter.
func generic[T any](x T) T {
	if true {
		var x T
		_ = x
	}
	return x
}

// A package-level variable declared later in the file.
func beforeLate() {
	late := 1
	_ = late
}

var late = 0

func afterLate() int { return late }

// A type switch whose case variable is shadowed in a later case only.
func typeSwitch(a interface{}) {
	switch t := a.(type) {
	case int:
		_ = t
	case string:
		{
			t := "x"
			_ = t
		}
	}
}

// Shadows onlyHere from an earlier file.
func shadowsOnlyHereEarly() {
	onlyHere := 1
	_ = onlyHere
}

// late2 is used before its declaration and before the shadowing one: inside
// the span, so reported unless strict (strict wants the shadowed one first).
func useLate2() int { return late2 }

func beforeLate2() {
	late2 := 1
	_ = late2
}

var late2 = 0

// tv is mentioned after the shadowing declaration only in a_test.go: the
// test variant of the package widens the span and reports here.
var tv int

func shadowsTv() {
	if true {
		tv := 1
		_ = tv
	}
}

type T struct{}

type Alias = int

type G[X any] struct{}

// A type name has the type it denotes; a generic type is not its instance.
func typeNames() {
	{
		var T T
		_ = T
	}
	{
		var Alias Alias
		_ = Alias
	}
	{
		var G G[int]
		_ = G
	}
	_, _, _ = T{}, Alias(0), G[int]{}
}

// A typed local constant used in an array length.
func localConst() {
	const N int = 3
	if true {
		N := 4
		_ = N
	}
	var a [N]int
	_ = a
}

// A halfwidth voiced sound mark is a letter in Go: %q keeps it as is.
var ｶﾞ int

func halfwidth() {
	if true {
		ｶﾞ := 1
		_ = ｶﾞ
	}
	_ = ｶﾞ
}
