// A struct declared in a function literal owns its fields wherever the literal is.
package initializers

// fl1

var FFl1 = func() any {
	type t struct{ a, b int }
	return t{}.a
}

// fl2

type leafFl2 struct{ z int }

var FFl2 = func() any {
	type t struct {
		a int
		l leafFl2
	}
	return t{}.a
}

// fl3

var FFl3 = func() any {
	type t = struct{ a, b int }
	return t{}.a
}

// fl4

var FFl4 = func() any {
	type t struct {
		a struct{ q int }
		b int
	}
	type u struct {
		a struct{ q int }
		b int
	}
	return u(t{}).a
}

// fl5

var FFl5 = func() any {
	type in struct{ q, r int }
	type t struct {
		in
		b int
	}
	return []any{t{q: 1}, in{}}
}

// fl6

type leafFl6 struct{ z int }

var deadFl6 = func() any {
	type t struct{ a leafFl6 }
	return t{}.a
}

func GFl6(leafFl6) {}

// fl7

type leafFl7 struct{ z int }

var FFl7 = func() any {
	for {
		type t []struct{ a leafFl7 }
		type s struct {
			B leafFl7
			f func(struct{ k leafFl7 })
		}
		return []any{t{}, s{}}
	}
}

// fl8

var FFl8, G = func() any {
	type t struct{ a, b int }
	return t{a: 1}
}, func() any {
	type t struct{ a, b int }
	return t{b: 1}
}

// fl9

type leafFl9 struct{ z int }

func fFl9(any) int { return 1 }

var _ = fFl9(func() {
	type t struct {
		a leafFl9
		b int
	}
	x := t{}
	_ = x.b
})

// fl10

func FFl10() any {
	g := func() any {
		type t struct{ a, b int }
		return func() any {
			type u struct {
				t
				c int
			}
			return u{}.a
		}
	}
	return g
}

// fl11

type leafFl11 struct{ z int }

type XFl11 struct{ f [1]int }
