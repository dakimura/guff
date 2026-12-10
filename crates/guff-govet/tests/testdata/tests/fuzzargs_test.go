// Package fuzzargs pins where the tests analyzer reports a fuzz target
// argument of an unaccepted type when the target is a function literal.
// x/tools v0.53 counts parameters with astutil.Fields — once per name, and
// once for a field with no names — so an unnamed parameter is reported at
// its own type; v0.52 counted names only and fell back to the FuncLit (or to
// the previous report's position). Measured against golangci-lint 2.16.0.
package fuzzargs

import "testing"

func FuzzUnnamedFirstBad(f *testing.F) {
	f.Fuzz(func(int,
		string) {
	})
}

func FuzzUnnamedSecond(f *testing.F) {
	f.Fuzz(func(*testing.T,
		string,
		complex64) {
	})
}

func FuzzUnnamedSeveral(f *testing.F) {
	f.Fuzz(func(*testing.T,
		complex64,
		int,
		complex128,
		[]int) {
	})
}

func FuzzUnnamedFirstAndLater(f *testing.F) {
	f.Fuzz(func(*testing.B,
		int,
		complex64) {
	})
}

func FuzzNamedGroups(f *testing.F) {
	f.Fuzz(func(t *testing.T, a, b string,
		c complex64, d int,
		e, g []string) {
	})
}

func FuzzNamedFirstBad(f *testing.F) {
	f.Fuzz(func(t *testing.B, a int,
		b complex64) {
	})
}

func FuzzFuncValue(f *testing.F) {
	g := func(*testing.T, complex64) {}
	f.Fuzz(g)
}
