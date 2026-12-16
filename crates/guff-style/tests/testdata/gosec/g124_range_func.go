// G124 (gosec v2.30.0 `cookieRoot`) in the body of a range over a function
// (`for … range seq` with an `iter.Seq`). go/ssa builds that body as a
// synthesized yield function, so a variable of the enclosing function used
// there is a free variable: kept in memory, loaded at each store (in the body
// and after it), and a literal bound outside does not see stores made inside.
// Variables declared in the body, and the key it declares, are locals of the
// yield function. A `return` with values in the body stores through the
// enclosing function's results, so its named results are free variables too
// (a bare `return` stores nothing). A type
// parameter ranges over a function when its core type is one. Each report
// below is golangci-lint 2.16.0's (compat/golden/cases/gosec-g124). Not
// modelled (guff reports nothing): a store on the declared key that reaches
// the body unchanged, which upstream reports at the yield function's
// parameter, wherever the iterator's type declares it (`$GOROOT/src/iter`
// for `iter.Seq`, the `k` of a local `func(yield func(k *http.Cookie) bool)`
// type, the parameter's type in an unnamed signature).
package rangefunc

import (
	"iter"
	"net/http"
)

func mk() *http.Cookie { return nil }

var b bool

// R1: outer local, one store in the body.
func R1(seq iter.Seq[int]) {
	c := mk()
	for range seq {
		c.Secure = true
	}
}

// R2: outer local, all three in the body, one after.
func R2(seq iter.Seq[int], w http.ResponseWriter) {
	c := mk()
	for range seq {
		c.Secure = true
		c.HttpOnly = true
		c.SameSite = http.SameSiteLaxMode
	}
	c.Name = "x"
	http.SetCookie(w, c)
}

// R3: literal outside, store inside.
func R3(seq iter.Seq[int]) {
	c := &http.Cookie{Name: "x"}
	for range seq {
		c.Secure = true
	}
}

// R4: local in the body.
func R4(seq iter.Seq[int]) {
	for range seq {
		c := mk()
		c.Secure = true
	}
}

// R6: outer parameter used in the body.
func R6(c *http.Cookie, seq iter.Seq[int]) {
	for range seq {
		c.Secure = true
	}
}

// R7: phi in the body over a body local.
func R7(seq iter.Seq[int]) {
	for range seq {
		var c *http.Cookie
		if b {
			c = mk()
		} else {
			c = mk()
		}
		c.Secure = true
	}
}

// R8: value-typed outer variable.
func R8(seq iter.Seq[int]) {
	var cv http.Cookie
	for range seq {
		cv.Secure = true
	}
	cv.HttpOnly = true
}

// R9: func literal in the body.
func R9(seq iter.Seq[int]) {
	for range seq {
		c := mk()
		func() {
			c.Secure = true
		}()
	}
}

// R10: range-func in a func literal.
func R10(seq iter.Seq[int]) {
	func() {
		c := mk()
		for range seq {
			c.Secure = true
		}
	}()
}

// R11: literal inside the body, store after a break.
func R11(seq iter.Seq[int]) {
	for range seq {
		c := &http.Cookie{Name: "x"}
		c.Secure = true
		if b {
			break
		}
	}
}

// R12: range key assigned to outer var.
func R12(seq iter.Seq[*http.Cookie]) {
	var c *http.Cookie
	for c = range seq {
		c.Secure = true
	}
}

// R13: outer var reassigned in the body.
func R13(seq iter.Seq[int]) {
	c := mk()
	for range seq {
		c = mk()
		c.Secure = true
	}
	c.HttpOnly = true
}

// R14: nested range-funcs.
func R14(seq iter.Seq[int]) {
	for range seq {
		c := mk()
		for range seq {
			c.Secure = true
		}
		c.HttpOnly = true
	}
}

// R15: range key reassigned.
func R15(seq iter.Seq[*http.Cookie]) {
	for c := range seq {
		if b {
			c = mk()
		}
		c.Secure = true
	}
}

// R16: secure bool from outer local used inside.
func R16(seq iter.Seq[int]) {
	t := true
	for range seq {
		c := &http.Cookie{Name: "x", HttpOnly: true, SameSite: http.SameSiteLaxMode}
		c.Secure = t
	}
}

// R17: range over a func literal directly.
func R17() {
	c := mk()
	for range func(yield func() bool) {} {
		c.Secure = true
	}
}

// R18: range over int (not a func): ordinary loop.
func R18() {
	c := mk()
	for range 3 {
		c.Secure = true
	}
}

// R19: a return in the body stores through the named results, so they are
// free variables of the yield function even when the body never names them.
func R19(seq iter.Seq[int]) (c *http.Cookie) {
	c = mk()
	for range seq {
		return nil
	}
	c.Secure = true
	return
}

// R20: the same, with the store after a later assignment.
func R20(seq iter.Seq[int]) (c *http.Cookie, err error) {
	for range seq {
		return nil, nil
	}
	c = mk()
	c.Secure = true
	return
}

// R21: a literal bound to such a named result does not see later stores.
func R21(seq iter.Seq[int]) (c *http.Cookie) {
	c = &http.Cookie{Name: "x"}
	for range seq {
		return nil
	}
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
	return
}

// R22: unnamed results are not captured.
func R22(seq iter.Seq[int]) *http.Cookie {
	c := mk()
	for range seq {
		return nil
	}
	c.Secure = true
	return c
}

// R23: a type parameter whose core type is a function.
func R23[S ~func(func(int) bool)](seq S) {
	c := mk()
	for range seq {
		c.Secure = true
	}
	c.HttpOnly = true
}

// R24: a type parameter constrained by iter.Seq.
func R24[S iter.Seq[int]](seq S) {
	c := &http.Cookie{Name: "x"}
	for range seq {
		c.Secure = true
	}
}

// R25: a type parameter with no core type is not ranged over here; a slice
// core type is an ordinary loop.
func R25[S ~[]int](s S) {
	c := mk()
	for range s {
		c.Secure = true
	}
}

// R26: a bare return in the body stores nothing: the named result stays a
// lifted local of the enclosing function.
func R26(seq iter.Seq[int]) (c *http.Cookie) {
	c = mk()
	for range seq {
		return
	}
	c.Secure = true
	return
}

// R27: the same from a nested range-over-func body.
func R27(seq iter.Seq[int]) (c *http.Cookie) {
	c = mk()
	for range seq {
		for range seq {
			if b {
				return
			}
		}
	}
	c.Secure = true
	return
}

// R28: a return with values from a nested body captures.
func R28(seq iter.Seq[int]) (c *http.Cookie) {
	c = mk()
	for range seq {
		for range seq {
			return nil
		}
	}
	c.Secure = true
	return
}

// R29: a return in a closure in the body belongs to the closure.
func R29(seq iter.Seq[int]) (c *http.Cookie) {
	c = mk()
	for range seq {
		_ = func() *http.Cookie { return nil }
	}
	c.Secure = true
	return
}
