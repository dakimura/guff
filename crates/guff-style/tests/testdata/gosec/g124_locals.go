// G124 (gosec v2.30.0 `cookieBoolValue`, PHASE10-LEDGER linters-b gosec #8):
// the value stored in Secure / HttpOnly is read the way go/ssa sees it after
// lifting — a go/types constant, a `!` chain, or a local whose reaching
// definition is one. Each `&http.Cookie{…}` below is reported or not exactly as
// golangci-lint 2.16.0 reports it (compat/golden/cases/gosec-g124).
package p

import (
	"errors"
	"net/http"
)

const T = true
const F = false

var gT = true

func full(c *http.Cookie) {} // helper

// 1. local true, negated: report (Secure = false)
func a1() *http.Cookie {
	t := true
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = !t
	return c
}

// 2. local false, negated: safe
func a2() *http.Cookie {
	f := false
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = !f
	return c
}

// 3. local true, plain
func a3() *http.Cookie {
	t := true
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = t
	return c
}

// 4. double negation
func a4() *http.Cookie {
	t := true
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = !!t
	return c
}

// 5. named const
func a5() *http.Cookie {
	c := &http.Cookie{HttpOnly: T, SameSite: http.SameSiteLaxMode}
	c.Secure = !F
	return c
}

// 6. global var
func a6() *http.Cookie {
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = gT
	return c
}

// 7. param
func a7(b bool) *http.Cookie {
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = !b
	return c
}

// 8. reassigned
func a8() *http.Cookie {
	f := true
	f = false
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = !f
	return c
}

// 9. reassigned in branch (phi)
func a9(x int) *http.Cookie {
	f := true
	if x > 0 {
		f = false
	}
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = !f
	return c
}

// 10. in literal
func a10() *http.Cookie {
	f := false
	return &http.Cookie{Secure: !f, HttpOnly: !f, SameSite: http.SameSiteLaxMode}
}

// 11. var decl
func a11() *http.Cookie {
	var f bool
	return &http.Cookie{Secure: !f, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 12. var decl with value
func a12() *http.Cookie {
	var t = true
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 13. address taken
func a13() *http.Cookie {
	t := true
	p := &t
	_ = p
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 14. captured by closure (read only)
func a14() *http.Cookie {
	t := true
	g := func() bool { return t }
	_ = g
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 15. HttpOnly via !f
func a15() *http.Cookie {
	f := false
	d := &http.Cookie{Secure: true, SameSite: http.SameSiteLaxMode}
	d.HttpOnly = !f
	return d
}

// 16. paren
func a16() *http.Cookie {
	t := true
	return &http.Cookie{Secure: (t), HttpOnly: !(!t), SameSite: http.SameSiteLaxMode}
}

// 17. reassign later (after use) — value at store is still true
func a17() *http.Cookie {
	t := true
	c := &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	t = false
	_ = t
	return c
}

// 18. local assigned from another local
func a18() *http.Cookie {
	t := true
	u := t
	return &http.Cookie{Secure: u, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 19. multi-assign
func a19() *http.Cookie {
	t, u := true, false
	return &http.Cookie{Secure: t, HttpOnly: !u, SameSite: http.SameSiteLaxMode}
}

// 20. closure body using outer const local
func a20() func() *http.Cookie {
	return func() *http.Cookie {
		t := true
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
}

// 21. typed bool
type B bool

func a21() *http.Cookie {
	t := true
	return &http.Cookie{Secure: bool(B(t)), HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 22. loop var reassign
func a22(xs []int) *http.Cookie {
	t := true
	for range xs {
		t = !t
	}
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 23. variable declared in outer if-init
func a23() *http.Cookie {
	if t := true; t {
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

// 24. && of consts
func a24() *http.Cookie {
	t := true
	return &http.Cookie{Secure: t && t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// 25. reassigned to the same value
func a25() *http.Cookie {
	t := false
	t = true
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

func b1(c *http.Cookie) { c.Name = "x" }

func b2(c *http.Cookie) {
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
}

func b3(c *http.Cookie, x bool) {
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
	c.Secure = x
}

func b4(x bool) *http.Cookie {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = x
	return c
}

func b5(x bool) *http.Cookie {
	c := &http.Cookie{Secure: x, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = true
	return c
}

func b6(c *http.Cookie) {
	t := true
	c.Secure = t
	c.HttpOnly = !!t
	c.SameSite = http.SameSiteLaxMode
}

func b7(x int) *http.Cookie {
	t := true
	switch x {
	case 1:
		t = false
	case 2:
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

func b8(x int) *http.Cookie {
	t := false
	if x > 0 {
		t = true
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

func b9(xs []int) *http.Cookie {
	t := true
	for range xs {
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

func b10(xs []int) *http.Cookie {
	t := true
	for range xs {
		c := &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
		t = false
		_ = c
	}
	return nil
}

func b11() *http.Cookie {
	t := true
	{
		t = false
	}
	return &http.Cookie{Secure: !t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

func b12() *http.Cookie {
	t := true
	defer func() { _ = t }()
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

func b13() (t bool) {
	t = true
	_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	return
}

func b14() *http.Cookie {
	var t, u = true, false
	return &http.Cookie{Secure: t, HttpOnly: !u, SameSite: http.SameSiteLaxMode}
}

func ok() (bool, error) { return true, errors.New("x") }

// loop: def in body before use
func c1(xs []int) {
	t := false
	for range xs {
		t = true
		_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
}

// if/else: write in then, use in else
func c2(x int) *http.Cookie {
	t := true
	if x > 0 {
		t = false
		_ = t
	} else {
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

// switch: write in earlier case
func c3(x int) *http.Cookie {
	t := true
	switch {
	case x > 1:
		t = false
		_ = t
	default:
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

// for with cond, write in post
func c4() {
	t := true
	for i := 0; i < 3; i, t = i+1, false {
		_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
}

// param reassigned
func c5(t bool) *http.Cookie {
	t = true
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// named result with defer
func c6() (t bool) {
	defer func() {}()
	t = true
	_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	return
}

// named result, zero
func c7() (t bool) {
	_ = &http.Cookie{Secure: !t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	return
}

// multi-value
func c9() *http.Cookie {
	t, _ := ok()
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// shadowing
func c10() *http.Cookie {
	t := false
	{
		t := true
		_ = t
	}
	return &http.Cookie{Secure: !t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// declared inside closure
func c11() func() *http.Cookie {
	return func() *http.Cookie {
		f := false
		return &http.Cookie{Secure: !f, HttpOnly: !f, SameSite: http.SameSiteLaxMode}
	}
}

// select comm write
func c12(ch chan bool) *http.Cookie {
	t := true
	select {
	case t = <-ch:
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	default:
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
}

// labeled loop with continue, write after use
func c13(xs []int) {
	t := true
L:
	for range xs {
		_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
		if len(xs) > 2 {
			continue L
		}
	}
}

// if-init
func c14() *http.Cookie {
	if f := false; len("a") > 0 {
		return &http.Cookie{Secure: !f, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

// type switch
func c15(v any) *http.Cookie {
	t := true
	switch v.(type) {
	case int:
		t = false
	case string:
		return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	return nil
}

// write inside nested if in a preceding block
func c16(x int) *http.Cookie {
	t := true
	{
		if x > 0 {
			t = false
		}
	}
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// later store with a local
func c17() *http.Cookie {
	f := false
	c := &http.Cookie{SameSite: http.SameSiteLaxMode}
	c.Secure = !f
	c.HttpOnly = !f
	return c
}

// var copied through two locals and a negation
func c18() *http.Cookie {
	a := false
	b := !a
	c := b
	return &http.Cookie{Secure: c, HttpOnly: (!(!c)), SameSite: http.SameSiteLaxMode}
}

// loop write after use, use in body
func c19(xs []int) {
	t := true
	for range xs {
		_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
		t = false
	}
}

// key of range
func c20(m map[bool]int) {
	for t := range m {
		_ = &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
}

// early return: the write never reaches the use (no Phi)
func d1(x bool) *http.Cookie {
	t := true
	if x {
		t = false
		return nil
	}
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = t
	return c
}

// panic in the branch
func d2(x bool) *http.Cookie {
	t := false
	if x {
		t = true
		panic("x")
	}
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = t
	return c
}

// loop body returns after the write
func d3(xs []int) *http.Cookie {
	t := true
	for range xs {
		t = false
		return nil
	}
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// switch clause returns after the write
func d4(x int) *http.Cookie {
	t := true
	switch x {
	case 1:
		t = false
		return nil
	}
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// the branch writes, then breaks out of the loop before returning
func d5(xs []int) *http.Cookie {
	t := true
	for range xs {
		if len(xs) > 1 {
			t = false
			break
		}
	}
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// identity conversion, and conversion to a named bool
func d6() (*http.Cookie, *http.Cookie) {
	t := true
	return &http.Cookie{Secure: bool(t), HttpOnly: true, SameSite: http.SameSiteLaxMode},
		&http.Cookie{Secure: bool(B(t)), HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

func set(c *http.Cookie) int { _ = c; return 0 }

// use in a switch tag
func d7() {
	t := true
	switch set(&http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}) {
	case 1:
		t = false
		_ = t
	}
}

// a local panic function is not the builtin
func d8(x bool) *http.Cookie {
	panic := func(string) {}
	t := true
	if x {
		t = false
		panic("x")
	}
	return &http.Cookie{Secure: t, HttpOnly: true, SameSite: http.SameSiteLaxMode}
}

// a later store makes a secure literal insecure
func d9() *http.Cookie {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.HttpOnly = false
	return c
}
