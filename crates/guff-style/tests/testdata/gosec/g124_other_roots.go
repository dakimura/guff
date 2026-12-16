// G124 (gosec v2.30.0 `cookieRoot`, PHASE10-LEDGER linters-b gosec #8): the
// cookies that are not a `&http.Cookie{…}` literal. Upstream keys a state by
// the SSA value a field store goes through and reports it at that value's
// position: a `Phi` and a value-typed variable at the declaration, a
// parameter at its name, a load of a variable kept in memory (global,
// captured, `&c`, a deferring function's named result) at the identifier of
// each store, a call / `new` / type assertion at the `(`, `*pp` at the `*`,
// a field at the selector, an element at the `[`, a receive at the `<-`. A
// definition with no position (nil, a tuple element, a range value, a type
// switch variable) is not reported. Each literal and root below is reported
// or not exactly as golangci-lint 2.16.0 reports it
// (compat/golden/cases/gosec-g124). Not modelled yet (guff reports nothing):
// a store through an embedded `http.Cookie` field, a function with `goto` or
// `fallthrough`, and a `Phi` in a function with `break`, `continue` or
// `select` (guff's structured merge search would see merges that go/ssa
// does not have); distinct merge points of one variable share one state.
package others

import "net/http"

var dev bool

func use(...any) {}

func mk() *http.Cookie { return nil }

func mk2() (*http.Cookie, error) { return nil, nil }

var g *http.Cookie

var gv http.Cookie

type holder struct {
	c  *http.Cookie
	cv http.Cookie
}

// a1 phi merge, store after
func a1() {
	var c *http.Cookie
	if dev {
		c = &http.Cookie{Name: "a", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	} else {
		c = &http.Cookie{Name: "b", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	c.Secure = false
	use(c)
}

// a2 phi merge, store safe all
func a2() {
	c := &http.Cookie{Name: "a"}
	if dev {
		c = &http.Cookie{Name: "b"}
	}
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteStrictMode
	use(c)
}

// a3 phi merge, partial
func a3() {
	c := &http.Cookie{Name: "a"}
	if dev {
		c = &http.Cookie{Name: "b"}
	}
	c.Secure = true
	use(c)
}

// a4 call result
func a4() {
	c := mk()
	c.Secure = false
	use(c)
}

// a5 call result direct
func a5() {
	mk().Secure = false
}

// a6 tuple call
func a6() {
	c, _ := mk2()
	c.Secure = false
	use(c)
}

// a7 global pointer
func a7() {
	g.Secure = false
}

// a8 global value
func a8() {
	gv.Secure = false
}

// a9 value local
func a9() {
	c := http.Cookie{Name: "x", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = false
	use(c)
}

// a10 var value local
func a10() {
	var c http.Cookie
	c.Secure = true
	use(c)
}

// a11 value local all safe
func a11() {
	var c http.Cookie
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
	use(c)
}

// a12 closure store
func a12() {
	c := &http.Cookie{Name: "x", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	func() {
		c.Secure = false
	}()
	use(c)
}

// a13 address taken
func a13() {
	c := &http.Cookie{Name: "x", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	pp := &c
	c.Secure = false
	use(pp)
}

// a14 deref of pointer-to-pointer
func a14(pp **http.Cookie) {
	(*pp).Secure = false
}

// a15 struct field pointer
func a15(h *holder) {
	h.c.Secure = false
}

// a16 struct field value
func a16(h *holder) {
	h.cv.Secure = false
}

// a17 slice index
func a17(cs []*http.Cookie) {
	cs[0].Secure = false
}

// a18 map lookup
func a18(m map[string]*http.Cookie) {
	m["a"].Secure = false
}

// a19 range value
func a19(cs []*http.Cookie) {
	for _, c := range cs {
		c.Secure = false
	}
}

// a20 type assert
func a20(x any) {
	x.(*http.Cookie).Secure = false
}

// a21 value param
func a21(c http.Cookie) {
	c.Secure = true
	use(c)
}

// a22 loop phi
func a22() {
	c := &http.Cookie{Name: "x"}
	for i := 0; i < 2; i++ {
		c.Secure = false
		c = &http.Cookie{Name: "y"}
	}
	use(c)
}

// a23 closure param-less with outer value
func a23() {
	var c http.Cookie
	func() {
		c.Secure = false
	}()
	use(c)
}

// a24 phi of call and literal
func a24() {
	c := mk()
	if c == nil {
		c = &http.Cookie{Name: "z"}
	}
	c.Secure = true
	c.HttpOnly = true
	use(c)
}

// a25 phi two stores at different points
func a25() {
	c := &http.Cookie{Name: "a"}
	if dev {
		c = &http.Cookie{Name: "b"}
	}
	c.Secure = false
	c.HttpOnly = true
	use(c)
}

// a26 closure, stores fix outer var
func a26() {
	c := &http.Cookie{Name: "x"}
	f := func() {
		c.Secure = true
		c.HttpOnly = true
		c.SameSite = http.SameSiteLaxMode
	}
	f()
	use(c)
}

// a27 global with two stores in separate funcs
func a27() {
	g.Secure = true
	g.HttpOnly = true
	g.SameSite = http.SameSiteLaxMode
}

// a28 new
func a28() {
	c := new(http.Cookie)
	c.Secure = false
	use(c)
}

// a29 address of value local
func a29() {
	var cv http.Cookie
	c := &cv
	c.Secure = false
	use(c)
}

// a30 named result
func a30() (c *http.Cookie) {
	c = mk()
	c.Secure = false
	return
}

// b1 type switch clause var
func b1(x any) {
	switch c := x.(type) {
	case *http.Cookie:
		c.Secure = false
	}
}

// b2 range with = assignment
func b2(cs []*http.Cookie) {
	var c *http.Cookie
	for _, c = range cs {
		c.Secure = false
	}
	use(c)
}

// b3 func literal param
var b3 = func(c *http.Cookie) {
	c.Secure = false
}

// b4 param copy
func b4(c *http.Cookie) {
	d := c
	d.Secure = false
}

// b5 value var split between outer and closure
func b5() {
	var c http.Cookie
	c.Secure = true
	func() {
		c.HttpOnly = true
		c.SameSite = http.SameSiteLaxMode
	}()
	use(c)
}

// b6/b7 value global completed across functions: silent
var gs http.Cookie

func b6() {
	gs.Secure = true
	gs.HttpOnly = true
}

func b7() {
	gs.SameSite = http.SameSiteLaxMode
}

// b8 identity conversion
func b8(x *http.Cookie) {
	(*http.Cookie)(x).Secure = false
}

// b9 channel receive
func b9(ch chan *http.Cookie) {
	(<-ch).Secure = false
}

// b11 value array element
func b11(arr *[2]http.Cookie) {
	arr[0].Secure = false
}

// b12 deref store on value param address
func b12(c http.Cookie) {
	p := &c
	p.Secure = false
	use(p)
}

// b13 loop over call results, header phi
func b13() {
	for c := mk(); c != nil; c = mk() {
		c.Secure = false
	}
}

// b14 param fixed completely: silent
func b14(c *http.Cookie) {
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
}

// b15 param then branch store
func b15(c *http.Cookie) {
	if dev {
		c = mk()
	}
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
}

// b17 tuple assign of a pointer var
func b17() {
	var c *http.Cookie
	var err error
	c, err = mk2()
	_ = err
	c.Secure = false
}

// b18 defer with named result
func b18() (c *http.Cookie) {
	defer func() {}()
	c = mk()
	c.Secure = false
	c.HttpOnly = false
	return
}

// b19 struct value local field
func b19() {
	var h holder
	h.cv.Secure = false
	h.c.Secure = false
	use(h)
}

// c1 receive in a one-case select: a plain receive, reported at the <-
func c1(ch chan *http.Cookie) {
	select {
	case c := <-ch:
		c.Secure = false
	}
}

// c2 receive in a select with two cases: Select + Extract, no position
func c2(ch chan *http.Cookie, done chan bool) {
	select {
	case c := <-ch:
		c.Secure = false
	case <-done:
	}
}

// c3 receive in a select with a default: no position
func c3(ch chan *http.Cookie) {
	var c *http.Cookie
	select {
	case c = <-ch:
		c.Secure = false
	default:
	}
}

// c4 type switch variable reassigned in its clause: the call
func c4(x any) {
	switch c := x.(type) {
	case *http.Cookie:
		c = mk()
		c.Secure = false
	}
}

// c5 type switch variable captured, then reassigned: a load at each store
func c5(x any) {
	switch c := x.(type) {
	case *http.Cookie:
		f := func() { use(c) }
		c = mk()
		c.Secure = false
		f()
	}
}

// c6-c9 the branch's write never falls through: no merge, the first call
func c6() {
	c := mk()
	if dev {
		c = mk()
		if dev {
			return
		} else {
			return
		}
	}
	c.Secure = false
}

func c7() {
	c := mk()
	if dev {
		c = mk()
		for {
		}
	}
	c.Secure = false
}

func c8(n int) {
	c := mk()
	if dev {
		c = mk()
		switch n {
		case 1:
			return
		default:
			panic("x")
		}
	}
	c.Secure = false
}

func c9(n int) {
	c := mk()
	if dev {
		c = mk()
		switch n {
		case 1:
			return
		}
	}
	c.Secure = false
}
