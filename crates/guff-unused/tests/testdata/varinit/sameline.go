// golangci-lint drops a finding when an object in use has the same name on the
// same line.
package sameline

type cfg1 struct{ cfg1 int }

func F1() any { return cfg1{} }

type cfg2 struct{ cfg2 int }

type cfg3 struct {
	cfg3 int
}

func F3() any { return cfg3{} }

func f4() int { type f4 int; return 1 }

func F4() int { return f4() }

var v5 = func() int { const v5 = 1; return 1 }

func F5() int { return v5() }

var v6 = func() int { const v6 = 1; return 1 }

func F7() { type t7 struct{ q int }; { type t7 int }; _ = t7{} }

// a method goes by the name of its type too

type m8 int; func (m8) q8() {}; func q8() {}

func F8() any { q8(); return m8(0) }

type m9 int; func (m m9) q9() {}; func q9() {}

func F9() any { m9(0).q9(); return m9(0) }

type b10 struct{ b10 struct{ b10 int } }

func F10() any { return b10{} }
