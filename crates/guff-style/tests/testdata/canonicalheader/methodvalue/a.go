// Method values of net/http.Header called through a local variable
// (lasiar/canonicalheader's `*types.Var` branch), and the shapes it skips.
package methodvalue

import "net/http"

type H = http.Header

type holder struct{ h http.Header }

type notHeader struct{}

func (notHeader) Get(string) string { return "" }

type myString string

const key = "x-const"

func basic(h http.Header) {
	get := h.Get
	get("x-basic") // reported, with a fix

	set := h.Set
	set("x-set", "v")
	add := h.Add
	add("x-add", "v")
	del := h.Del
	del("x-del")
	values := h.Values
	values("x-values")

	get("X-Basic") // canonical
	get(key)       // constant: reported, no fix
}

func indexed(h http.Header) {
	i, v := 0, h.Get
	_ = i
	v("x-indexed")

	a, b := h.Get, h.Set
	a("x-first")
	b("x-second", "v")

	c, d := h.Get, 1 // multi
	_ = d
	c("x-multi")
}

func varSpec(h http.Header) {
	var get = h.Get // ValueSpec: parser Decl is not an AssignStmt
	get("x-varspec")
}

func notIdent(s holder) {
	get := s.h.Get // X is a selector
	get("x-notident")
}

func reassigned(h, other http.Header) {
	get := h.Get
	get = other.Get
	get("x-reassigned")
}

func redeclared(h http.Header, n notHeader) {
	get := n.Get
	get, err := h.Get, error(nil) // redeclare: Obj stays on the first :=
	_ = err
	get("x-redeclared")
}

func param(get func(string) string) {
	get("x-param")
}

func namedResult(h http.Header) (get func(string) string) {
	get = h.Get
	get("x-named-result")
	return
}

func alias(h H) {
	get := h.Get
	get("x-alias")
}

func pointer(h *http.Header) {
	get := h.Get // *http.Header is not Named
	get("x-pointer")
	h.Get("x-pointer-direct")
}

func other(n notHeader) {
	get := n.Get
	get("x-other")
}

func casts(h http.Header, f func(string) string) {
	get := h.Get
	get(string(myString("x-cast")))
	h.Get(string(myString("x-cast-direct")))
	h.Get(f("x-func-var"))
	h.Get(string(f("x-func-var-cast")))
}

func ifInit(h http.Header) {
	if get := h.Get; true {
		get("x-ifinit")
	}
}

func closure(h http.Header) {
	get := h.Get
	func() {
		get("x-closure")
	}()
}

func shadow(h http.Header, n notHeader) {
	get := h.Get
	{
		get := n.Get
		get("x-shadow-inner")
	}
	get("x-shadow-outer")
}

func paren(h http.Header) {
	get := (h.Get)
	get("x-paren")
	g2 := h.Get
	(g2)("x-paren-call")
}

func pkgLevel() {
	pkgGet("x-pkg-other-file")
	samefileGet("x-pkg-same-file")
}

var samefileGet = http.Header{}.Get

type namedFunc func(string) string

type aliasFunc = func(string) string

// The key's cast peel stops only when the callee object's recorded type is a
// *types.Signature: a named or aliased func type is peeled like a conversion,
// and so is a builtin.
func peel(h http.Header, nf namedFunc, af aliasFunc, f func(string) string) {
	h.Get(nf("x-named-func"))
	h.Get(af("x-alias-func"))
	h.Get(f("x-plain-func"))
	h.Get(min("x-min", "y"))
	h.Get(strFn("x-strfn"))
	get := h.Get
	get(nf("x-named-func-value"))
}

func strFn(s string) string { return s }
