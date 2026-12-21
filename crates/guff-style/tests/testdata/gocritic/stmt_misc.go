package gocritic

import (
	"io"
	"net/http"
	web "net/http"
)

// initClause, typeAssertChain, typeSwitchVar, evalOrder (`astwalk.stmtWalker`)
// and returnAfterHttpError (gogrep).

type scT struct {
	f  any
	fn func() int
	a  []any
}

func (t *scT) Ptr(args ...any) int { return 0 }
func (t scT) Val(args ...any) int  { return 0 }
func (t *scT) Self() *scT          { return t }

func scCall(args ...any) bool { return true }

func initClauses(n int, ch chan int, p *scT) {
	if scCall(); n > 0 {
	}
	if n++; n > 0 {
	} else if n--; n > 0 {
	} else if ch <- n + 1*2; n > 0 {
	}
	if <-ch; n > 0 {
	}
	if scCall(func() {
		println(n) // comment
	}); n > 0 {
	}
	if scCall(func() {}, []int{1, 2}, map[string]int{"a": 1}, n+1*2, p.a[1:2], -n, ch); n > 0 {
	}
	if scCall(
		n,
		"two",
	); n > 0 {
	}
	if scCall(struct {
		// doc
		a int // trailing
	}{}); n > 0 {
	}
	if (scCall)(); n > 0 {
	}
	if x := 1; x > 0 {
	}
	if n = 1; n > 0 {
	}
	if n += 1; n > 0 {
	}
	if ; n > 0 {
	}
	switch scCall(); n {
	}
	switch n++; {
	}
	switch ; n {
	}
	switch x := 1; x {
	}
	switch ch <- 1; {
	case n > 0:
		if p.Ptr(p.a...); n > 0 {
		}
	}
	switch scCall(); v := p.f.(type) {
	default:
		_ = v
	}
	for scCall(); n > 0; n++ {
	}
	func() {
		if scCall(); n > 0 {
		}
	}()
}

var initClausePkg = func() {
	if scCall(); true {
	}
}

func assertChains(v, w any, s scT) {
	// two
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := v.(string); ok {
		_ = x
	}
	// one
	if x, ok := v.(int); ok {
		_ = x
	} else {
		if x, ok := v.(string); ok {
			_ = x
		}
	}
	// types expr_text cannot print
	if x, ok := v.([]int); ok {
		_ = x
	} else if x, ok := v.(map[string]int); ok {
		_ = x
	} else if x, ok := v.(func(int) error); ok {
		_ = x
	}
	if x, ok := v.(func(a int)); ok {
		_ = x
	} else if x, ok := v.(func(b int)); ok {
		_ = x
	}
	// duplicated type: the chain is given up, the rest starts over
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := v.(string); ok {
		_ = x
	} else if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := v.(bool); ok {
		_ = x
	}
	if x, ok := v.([]int); ok {
		_ = x
	} else if x, ok := v.([]int); ok {
		_ = x
	}
	// mixed operand
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := v.(string); ok {
		_ = x
	} else if x, ok := w.(bool); ok {
		_ = x
	}
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := w.(string); ok {
		_ = x
	} else if x, ok := w.(bool); ok {
		_ = x
	}
	// interrupted, then a second chain
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := v.(string); ok {
		_ = x
	} else if w == nil {
	} else if x, ok := w.(int); ok {
		_ = x
	} else if x, ok := w.(string); ok {
		_ = x
	}
	if x, ok := v.(int); ok {
		_ = x
	} else if w == nil {
	} else if x, ok := w.(int); ok {
		_ = x
	} else if x, ok := w.(string); ok {
		_ = x
	}
	// shapes
	if _, ok := v.(int); ok {
	} else if _, ok := v.(string); ok {
	} else {
	}
	if x, ok := s.f.(int); ok {
		_ = x
	} else if x, ok := s.f.(string); ok {
		_ = x
	}
	if x, ok := v.(int); !ok {
		_ = x
	} else if x, ok := v.(string); ok {
		_ = x
	}
	if x, ok := v.(int); ok {
		_ = x
		if x, ok := v.(int); ok {
			_ = x
		} else if x, ok := v.(string); ok {
			_ = x
		}
	} else if x, ok := v.(string); ok {
		_ = x
	}
	var x int
	var ok bool
	if x, ok = v.(int); ok {
	} else if x, ok = v.(int); ok {
	}
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := (v).(string); ok {
		_ = x
	}
	if x, ok := v.(int); ok {
		_ = x
	} else if x, ok := v.((string)); ok {
		_ = x
	} else if x, ok := v.(string); ok {
		_ = x
	}
	_, _ = x, ok
	// `f(xs...)` is not `f(xs)`
	if x, ok := scAny(s.a...).(int); ok {
		_ = x
	} else if x, ok := scAny(s.a).(string); ok {
		_ = x
	}
	if x, ok := scAny(s.a...).(int); ok {
		_ = x
	} else if x, ok := scAny(s.a...).(string); ok {
		_ = x
	}
}

func scAny(args ...any) any { return nil }
func scBox(args ...any) scT { return scT{} }

func typeSwitches(v any, s scT, i int, p *any, f func() any) int {
	switch v.(type) {
	case int:
		return v.(int)
	}
	switch v.(type) {
	case int:
		return v.(int)
	case string:
		return len(v.(string))
	case []int, []string:
		return len(v.([]int))
	case []bool:
		println(1)
		return len(v.([]bool))
	case bool:
		_ = v.(int)
	default:
		_ = v.(bool)
	}
	switch v.(type) {
	case int:
		v := any(v)
		_ = v.(int)
	case string:
		{
			v := any(s)
			_ = v.(string)
		}
	case bool:
		{
			v := any(s)
			_ = v.(bool)
		}
		_ = v.(bool)
	case byte:
		if v := any(s); v.(byte) > 0 {
			_ = v
		}
	case error:
		func(v any) { _ = v.(error) }(v)
	case float64:
		func(v any) { _ = v.(float64) }(v.(float64))
	case float32:
		println(v.(float32), func(v any) any { return v.(float32) }(1))
	}
	switch s.f.(type) {
	case int:
		return s.f.(int)
	case string:
		s := scT{}
		_ = s.f.(string)
	}
	switch s.a[i].(type) {
	case int:
		return s.a[i].(int)
	case string:
		_ = s.a[i+1].(string)
	}
	switch (*p).(type) {
	case int:
		return (*p).(int)
	}
	switch f().(type) {
	case int:
		return f().(int)
	}
	switch (v).(type) {
	case int:
		return (v).(int)
	}
	switch scPkgVar.(type) {
	case int:
		return scPkgVar.(int)
	}
	switch s.Self().f.(type) {
	case map[string]int:
		return len(s.Self().f.(map[string]int))
	}
	switch scBox(s.a...).f.(type) {
	case int:
		return scBox(s.a).f.(int)
	}
	switch scBox(s.a...).f.(type) {
	case int:
		return scBox(s.a...).f.(int)
	}
	switch v := v.(type) {
	case int:
		return any(v).(int)
	}
	switch i := 1; v.(type) {
	case int:
		return v.(int) + i
	}
	return 0
}

var scPkgVar any

type scEmbed struct{ scT }

type scGen[T any] struct{ v T }

func (g *scGen[T]) Ptr() T { return g.v }
func (g scGen[T]) Val() T  { return g.v }

type scIface interface{ Ptr(args ...any) int }

func evalPtr(x scT) (scT, int)   { return x, x.Ptr() }
func evalVal(x scT) (scT, int)   { return x, x.Val() }
func evalPP(x *scT) (*scT, int)  { return x, x.Ptr() }
func evalOne(x scT) int          { return x.Ptr() }
func evalFlip(x scT) (int, scT)  { return x.Ptr(1+2*3, "a"), x }
func evalAddr(x scT) (scT, bool) { return x, scCall(&x) }
func evalAddrDeep(x scT) (scT, bool) {
	return x, scCall(1, []any{&x}, func() { scCall(&x) })
}
func evalAddrField(x scT) (scT, bool) { return x, scCall(&x.f) }
func evalAddrParen(x scT) (scT, bool) { return x, scCall(&(x)) }
func evalBoth(x scT) (scT, int)       { return x, x.Ptr(&x) }
func evalTwice(x scT) (scT, scT, int) { return x, x, x.Ptr() }
func evalCalls(x scT) (scT, int, int) { return x, x.Ptr(), x.Ptr(2) }
func evalMulti(x scT) (scT, int) {
	return x, x.Ptr(
		1,
		func() {
			println() // comment
		},
	)
}
func evalStruct(x scT) (scT, bool) {
	return x, scCall(&x, struct {
		// doc
		a int // trailing
	}{})
}
func evalEmbed(x scEmbed) (scEmbed, int)      { return x, x.Ptr() }
func evalIface(x scIface) (scIface, int)      { return x, x.Ptr() }
func evalChain(x scT) (scT, *scT)             { return x, x.Self().Self() }
func evalWrapped(x scT) (scT, int)            { return x, 1 + x.Ptr() }
func evalParen(x scT) (scT, int)              { return x, (x.Ptr()) }
func evalParenFun(x scT) (scT, int)           { return x, (x.Ptr)() }
func evalParenIdent(x scT) (scT, int)         { return (x), x.Ptr() }
func evalInst(x scGen[int]) (scGen[int], int) { return x, x.Ptr() }
func evalInstVal(x scGen[int]) (scGen[int], int) {
	return x, x.Val()
}
func evalGeneric[T any](x scGen[T]) (scGen[T], T) { return x, x.Ptr() }
func evalLocal() (scT, int) {
	x := scT{}
	return func() (scT, int) { return x, x.Ptr() }()
}

var evalPkg = func(x scT) (scT, int) { return x, x.Ptr() }

func httpErrors(w http.ResponseWriter, r *http.Request, err error) {
	if err != nil {
		http.Error(w, err.Error(), 500)
	}
	if err != nil {
		println()
		http.Error(w, "a", 500)
	}
	if err := scErr(); err != nil {
		http.Error(w, "init", 500)
	}
	if err != nil {
		http.Error(w, "then with else", 500)
	} else {
		println()
	}
	if err == nil {
	} else if err != io.EOF {
		http.Error(w, "else if", 500)
	}
	if err == nil {
	} else {
		http.Error(w, "else", 500)
	}
	if err != nil {
		http.Error(w, "return", 500)
		return
	}
	if err != nil {
		(http.Error(w, "paren", 500))
	}
	if err != nil {
		(http.Error)(w, "paren fun", 500)
	}
	if err != nil {
		web.Error(w, "alias", 500)
	}
	if err != nil {
		defer http.Error(w, "defer", 500)
	}
	if err != nil {
		{
			http.Error(w, "block", 500)
		}
	}
	if err != nil {
		http := scHTTP{}
		http.Error(w, "shadowed", 500)
	}
	if err != nil {
		http.NotFound(w, r)
	}
	if err != nil {
		http.Error(scArgs())
	}
	if err != nil {
		if err != io.EOF {
			http.Error(w, "nested", 500)
		}
	}
}

func scErr() error { return nil }

func scArgs() (http.ResponseWriter, string, int) { return nil, "", 0 }

type scHTTP struct{}

func (scHTTP) Error(w http.ResponseWriter, s string, n int) {}

var httpPkg = func(w http.ResponseWriter, err error) {
	if err != nil {
		http.Error(w, "package literal", 500)
	}
}
