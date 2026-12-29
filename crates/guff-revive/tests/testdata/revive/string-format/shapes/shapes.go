package shapes

import (
	"errors"
	"fmt"
)

type T struct {
	Field string
	Other string
}

type inner struct{}

func (inner) F(s string) {}

type outer struct{ y inner }

func plain(s ...any)           {}
func negated(s ...any)         {}
func custom(s ...any)          {}
func four(s ...any)            {}
func blank(s ...any)           {}
func bang(s ...any)            {}
func empty(s ...any)           {}
func noSlash(s ...any)         {}
func second(s ...any)          {}
func field(s ...any)           {}
func secondField(s ...any)     {}
func generic[P any](s string)  {}
func curried() func(s string)  { return nil }
func lines(s ...any)           {}
func word(s ...any)            {}
func boundary(s ...any)        {}
func quoted(s ...any)          {}
func class(s ...any)           {}
func fold(s ...any)            {}
func twice(s ...any)           {}

const constant = "bad"

func calls(o outer, x inner) {
	// The forms of an argument.
	plain("ok")
	plain("bad")
	negated("ok")
	negated("bad")
	custom("bad")
	four("bad")
	blank("bad")

	// The forms of a pattern.
	bang("a")
	bang("!ok")
	empty("anything")
	noSlash("a")
	noSlash("b")

	// The forms of a scope.
	fmt.Println("bad")
	errors.New("bad")
	_ = errors.New("bad")
	x.F("bad")
	o.y.F("bad")
	second("bad", "bad")
	second("bad")
	field(T{Field: "bad", Other: "bad"})
	field(T{Other: "bad"})
	secondField("bad", T{Field: "bad"})
	twice("bad", "bad")

	// What is not looked at.
	plain()
	plain(constant)
	plain("bad" + "bad")
	plain(("bad"))
	plain('b')
	plain(1)
	field("bad")
	field(&T{Field: "bad"})
	field(T{"bad", "bad"})
	field(T{Field: constant})
	field(T{Field: ("bad")})
	field(map[string]string{"Field": "bad"})
	generic[int]("bad")
	curried()("bad")
	(plain)("bad")

	// A key that is a variable names a field too, and the last one counts.
	Field, Other := "a", "b"
	field(map[string]string{Field: "bad", Other: "ok"})
	field(map[string]any{Field: "bad", Field: "ok"})
	field(map[string]any{Field: "ok", Field: "bad"})
	field(map[string]any{Field: "bad", Field: 1})

	// Nested calls.
	plain(fmt.Sprint(errors.New("bad")), func() { plain("bad") })

	// The source between the quotes is matched, not the value.
	lines("a\n")
	lines(`a
b`)
	lines(`a\n`)
	lines("ab")

	// Go's classes are ASCII.
	word("abc")
	word("日本")
	word("é")
	boundary("éa")
	boundary("ba")
	fold("K")
	fold("k")

	// Syntax the regex crate reads in another way, or not at all.
	quoted("a.b")
	quoted("axb")
	class("&")
	class("b")
}
