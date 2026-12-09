// Package wnl exercises whyNoLint.
package wnl

//nolint:unused
func f1() {}

//nolint:unused,errcheck
func f2() {}

// nolint:unused
func f3() {}

//nolint:unused //
func f4() {}

//nolint:unused // has a reason
func f5() {}

//nolint:unused nonsense
func f6() {}

// leading doc line
//nolint:unused
func f7() {}

/* block */
//nolint:unused
func f8() {}

//nolint:gocritic
func f9() {}

//nolint
func f10() {}

func f11() {
	x := 1 //nolint:ineffassign
	_ = x
	y := 2 //nolint:ineffassign // fine
	_ = y
}

//   nolint:unused
func f12() {}

/* nolint */
func f13() {}

//nolint:unused//reason
func f14() {}

var v = 1 //nolint:unused

//nolint:revive
type T struct {
	A int //nolint:unused
}
