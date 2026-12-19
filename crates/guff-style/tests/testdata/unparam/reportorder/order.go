// Package reportorder: several unparam findings on one line. Upstream sorts
// its issues by position, so with golangci-lint's default uniq-by-line the
// leftmost one survives — here always a parameter, although the result
// families are checked first.
package reportorder

type cond struct{ n int }

var sink int

// `b is unused` (col of b) and `result 0 (…cond) is never used`.
func newCond(a int, b string) (cond, string) {
	return cond{n: a}, "x"
}

func useNewCond() {
	_, s1 := newCond(1, "a")
	_, s2 := newCond(2, "b")
	sink += len(s1 + s2)
}

// `b is unused` and `result 0 (error) is always nil`.
func alwaysNil(a int, b int) error {
	sink += a
	return nil
}

func useAlwaysNil() {
	_ = alwaysNil(1, 2)
	_ = alwaysNil(2, 3)
}

// A literal with the same pair.
func lit() {
	f := func(a int, b string) (cond, string) { return cond{n: a}, "y" }
	_, s1 := f(1, "a")
	_, s2 := f(2, "b")
	sink += len(s1 + s2)
}

// Result on its own line: both survive.
func split(a int, b string) (
	cond, string) {
	return cond{n: a}, "z"
}

func useSplit() {
	_, s1 := split(1, "a")
	_, s2 := split(2, "b")
	sink += len(s1 + s2)
}
