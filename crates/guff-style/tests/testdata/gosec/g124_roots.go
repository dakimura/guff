// G124 (gosec v2.30.0 `trackCookieFieldStore` / `cookieRoot`, PHASE10-LEDGER
// linters-b gosec #8): a later `c.F = v` changes a literal's verdict only when
// `c` is, at that store, the SSA value of `&http.Cookie{…}` itself — a lifted
// local whose single reaching definition is the literal or a copy of it.
// Same-named variables in sibling or inner scopes, a reassigned variable, a
// merge after a branch, a closure and an address-taken variable all root
// elsewhere (those roots — a `Phi`, a load — are reported by upstream at the
// variable or the store, which guff does not model yet: PHASE10-LEDGER). A literal with no fields stores nothing and is not reported
// unless a store joins it. Each literal below is reported or not exactly as
// golangci-lint 2.16.0 reports it (compat/golden/cases/gosec-g124).
package roots

import "net/http"

var dev bool

func use(*http.Cookie) {}

// 1. same name in a sibling scope: only the second literal is reported
func sibling() {
	if dev {
		cookie := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
		use(cookie)
		return
	}
	cookie := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	cookie.HttpOnly = false
	use(cookie)
}

// 2. variable reused: the store lands on the second literal
func reuse() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	use(c)
	c = &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.HttpOnly = false
	use(c)
}

// 4. straight-line store: report
func straight() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = false
	use(c)
}

// 5. straight-line fix: silent
func fixup() {
	c := &http.Cookie{Secure: false, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = true
	use(c)
}

// 6. store on one branch, no reassignment: same allocation, report
func branchStore() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	if dev {
		c.Secure = false
	}
	use(c)
}

// 7. var declaration: report
func varDecl() {
	var c = &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	c.Secure = false
	use(c)
}

// 8. store through a copy: report
func otherVar() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	d := c
	d.Secure = false
	use(c)
}

// 9. store in a loop that does not write c: report
func loopStore() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	for i := 0; i < 2; i++ {
		c.Secure = false
	}
	use(c)
}

// 10. copy taken before c is reassigned: the first literal is reported
func copyThenReassign() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	d := c
	c = &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	d.Secure = false
	use(c)
	use(d)
}

// 11. same name in an inner block: only the inner literal is reported
func shadowInner() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	{
		c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
		c.Secure = false
		use(c)
	}
	use(c)
}

// 12. fix through a chain of copies: silent
func copyChainFix() {
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	d := c
	e := (d)
	e.Secure = true
	use(c)
}

// 13. empty literal completed by stores: silent
func emptyThenFix() {
	c := &http.Cookie{}
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteStrictMode
	use(c)
}

// 14. empty literal, one store: report
func emptyThenPartial() {
	c := &http.Cookie{}
	c.Secure = true
	use(c)
}

// 15. empty literal, no store: silent
func emptyOnly() {
	use(&http.Cookie{})
	c := &http.Cookie{}
	use(c)
}

// 16. declared first, assigned, then completed: silent
func storeBeforeLit() {
	var c *http.Cookie
	c = &http.Cookie{Name: "x"}
	c.Secure = true
	c.HttpOnly = true
	c.SameSite = http.SameSiteLaxMode
	use(c)
}

// 17. literal per branch: only the one never completed is reported
func elseBranchLit() {
	var c *http.Cookie
	if dev {
		c = &http.Cookie{Name: "a"}
		c.Secure, c.HttpOnly, c.SameSite = true, true, http.SameSiteLaxMode
	} else {
		c = &http.Cookie{Name: "b"}
	}
	use(c)
}


// 18. store through an explicit dereference: joins, silent
func derefFix() {
	c := &http.Cookie{HttpOnly: true, SameSite: http.SameSiteLaxMode}
	(*c).Secure = true
	use(c)
}

// 19. ... and report
func derefBreak() {
	c := &http.Cookie{Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	(*c).Secure = false
	use(c)
}

// 20. empty literal joined by c.F++: report
func incEmpty() {
	c := &http.Cookie{}
	c.MaxAge++
	use(c)
}

func nil2() (error, string) { return nil, "" }

// 21. empty literal joined by a tuple assignment: report
func tupleEmpty() {
	c := &http.Cookie{}
	var err error
	err, c.Value = nil2()
	_ = err
	use(c)
}

// 22. empty literal joined by a range clause: report
func rangeEmpty(xs []string) {
	c := &http.Cookie{}
	for _, c.Value = range xs {
	}
	use(c)
}

// 23. empty literal joined by op=: report
func opAssignEmpty() {
	c := &http.Cookie{}
	c.MaxAge += 1
	use(c)
}

// 24. parameter reassigned before the stores: only the literal is reported
func paramReassigned(c *http.Cookie) {
	c = &http.Cookie{Name: "x"}
	c.Secure, c.HttpOnly = true, true
	use(c)
}

// 25. parameter stored, then reassigned: both are reported
func paramStoreThenReassign(c *http.Cookie) {
	c.Secure = true
	c = &http.Cookie{Name: "x"}
	c.HttpOnly = true
	use(c)
}

// 26. parameter merged with a literal: the merge is reported at the parameter
func paramBranchReassign(c *http.Cookie) {
	if dev {
		c = &http.Cookie{Name: "x", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
	}
	c.Secure = true
	use(c)
}

// 27. parameter shadowed in an inner block: silent
func paramShadow(c *http.Cookie) {
	{
		c := &http.Cookie{Name: "x", Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode}
		c.Secure = true
		use(c)
	}
	use(c)
}
