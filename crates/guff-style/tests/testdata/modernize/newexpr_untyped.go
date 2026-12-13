//go:build go1.26

// Package newexpruntyped holds the argument shapes that x/tools v0.53.0's
// newexpr decides by re-type-checking the argument on its own, in the scope of
// the call (`types.CheckExpr(pass.Fset, pass.Pkg, call.Pos(), arg, …)`), and
// comparing its *default* type with the wrapper's element type.
//
// Every line is measured against golangci-lint 2.16.0. "report" lines are
// reported there; "silent" lines are not.
package newexpruntyped

import (
	"math"
	"time"
)

type flag bool

func boolOf(b bool) *bool { return &b }

func flagOf(f flag) *flag { return &f }

func intOf(i int) *int { return &i }

func int64Of(i int64) *int64 { return &i }

func float32Of(f float32) *float32 { return &f }

func float64Of(f float64) *float64 { return &f }

func runeOf(r rune) *rune { return &r }

func byteOf(b byte) *byte { return &b }

func durOf(d time.Duration) *time.Duration { return &d }

func ptrOf(p *int) **int { return &p }

func fnOf(f func(int)) *func(int) { return &f }

func anyOf[T any](x T) *T { return &x }

func gen[T any](T) {}

func conv[A, B any](a A) (b B) { return }

func convOf(f func(int) string) *func(int) string { return &f }

const typedFlag flag = true

// Untyped non-constant expressions take their type from the parameter, but
// have their default type as the operand of new (go.dev/issue/83039).
func untypedNonConstant(n uint, x int64, f flag, p *int) {
	_ = boolOf(n > 0)          // report: untyped bool → bool
	_ = flagOf(n > 0)          // silent: bool, not flag
	_ = flagOf(n > 0 && f)     // report: a typed operand makes && typed
	_ = flagOf(n > 0 && n < 5) // silent: untyped bool
	_ = flagOf(!(n > 0))       // silent: untyped bool
	_ = flagOf(!f)             // report: typed flag
	_ = boolOf(p == nil)       // report: untyped bool
	_ = intOf(1 << n)          // report: untyped int → int
	_ = int64Of(1 << n)        // silent: int, not int64
	_ = int64Of(x << n)        // report: typed left operand
	_ = int64Of((1 << n) + 1)  // silent: untyped int
	_ = int64Of(x + 1<<n)      // report: typed int64
	_ = anyOf(1 << n)          // report: int
	_ = anyOf(n > 0)           // report: bool
	_ = anyOf[flag](n > 0)     // silent: bool, not flag
	_ = runeOf('a' << n)       // report: untyped rune → rune
	_ = int64Of(-(1 << n))     // silent: untyped int
}

func typedConstants() {
	_ = flagOf(typedFlag && typedFlag) // report: typed flag
	_ = flagOf(!typedFlag)             // report: typed flag
	_ = flagOf(typedFlag == true)      // silent: a comparison is untyped bool
}

func nilArgs() {
	_ = ptrOf(nil)       // silent: new(nil) is ill-typed
	_ = anyOf[*int](nil) // silent
	_ = ptrOf((nil))     // silent
}

// Any func type inside the argument (go.dev/issue/83063).
func funcTypes() {
	_ = anyOf(func() int { return 1 }()) // silent: func literal
	_ = anyOf((func())(nil))             // silent: conversion to a func type
	_ = intOf(len([]func(){}))           // silent: func type in a composite type
	_ = anyOf(interface{ M() }(nil))     // silent: an interface method is a FuncType
	_ = fnOf(gen)                        // silent: instantiation inferred from the parameter
	_ = fnOf(gen[int])                   // report: explicitly instantiated
	_ = convOf(conv[int])                // silent: B is inferred from the parameter
	_ = convOf(conv[int, string])        // report: fully instantiated
}

// The check runs at the call position, so local and imported names resolve.
func localAndImported() {
	const k = 1
	const k64 int64 = 1
	const r = 'a'
	_ = intOf(k)                  // report
	_ = int64Of(k)                // silent: untyped int → int
	_ = int64Of(k64)              // report
	_ = intOf(1 + k)              // report
	_ = intOf(int(k))             // report
	_ = runeOf(r)                 // report
	_ = int64Of(r)                // silent: rune, not int64
	_ = intOf(math.MaxInt8)       // report
	_ = int64Of(math.MaxInt8)     // silent
	_ = float64Of(math.Pi)        // report
	_ = float32Of(math.Pi)        // silent
	_ = durOf(time.Second)        // report: typed Duration
	_ = durOf(2 * time.Second)    // report
	_ = int64Of(math.MaxInt8 + k) // silent
	_ = byteOf("abc"[0])          // report: typed byte
	{
		const k = 2.5
		_ = float64Of(k) // report: the inner k
		_ = intOf(k * 2) // silent: untyped float
	}
}

// Builtins whose result is untyped when their operands are.
func builtins(x int64) {
	_ = intOf(min(1, 2))        // report
	_ = int64Of(min(1, 2))      // silent
	_ = int64Of(max(x, 1))      // report: typed operand
	_ = float64Of(real(1 + 2i)) // report
	_ = float32Of(real(1 + 2i)) // silent: untyped float → float64
	_ = float64Of(imag(2i))     // report
	_ = anyOf(complex(1, 2))    // report
	_ = float64Of(min(1, 2.5))  // report
}

func constantShifts() {
	_ = anyOf(1.0 << 2)     // report: a constant shift of an untyped float is an int
	_ = intOf(1.0 << 2)     // report
	_ = float64Of(1.0 << 2) // silent
	_ = runeOf('a' << 1)    // report: rune stays rune
}

func nonConstantShifts(n uint) {
	const f = 2.0
	_ = intOf(1.0 << n) // silent: a non-constant shift keeps the untyped float
	_ = intOf(f << n)   // silent
	_ = intOf(1 << n)   // report
}

func first[S ~[]E, E any](s S) E { return s[0] }

func pair[A any, B interface{ []A }](a A) B { return nil }

func mk[A any, S ~[]A](a A) S { return nil }

func chain[A any, B interface{ []A }, C interface{ map[int]B }](a A) C { return nil }

func firstOf(f func([]int) int) *func([]int) int { return &f }

func pairOf(f func(int) []int) *func(int) []int { return &f }

func chainOf(f func(int) map[int][]int) *func(int) map[int][]int { return &f }

// Standalone, funcInst completes a partial instantiation from the
// constraints' core types alone; only what is still missing needed the
// parameter.
func coreTypeInference() {
	_ = firstOf(first[[]int])      // report: E from S's core type ~[]E
	_ = pairOf(pair[int])          // report: B is the core type []A
	_ = chainOf(chain[int])        // report: B then C, transitively
	_ = pairOf(mk[int])            // silent: S's core type is ~[]A, not exact
	_ = firstOf(first[[]int, int]) // report: fully instantiated
}
