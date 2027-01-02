// Package ir has the shapes where honnef's IR differs from go/ssa's.
package ir

import "fmt"

type arr2 [2]any

func use(...any) {}

func assigned(b bool) {
	zs := []any{}
	use(len(zs))
	zs = []any{2: "x"}
	fmt.Printf("%d", zs...)
	ys, n := []any{2: "x"}, 1
	fmt.Printf("%d", ys...)
	ys, m := []any{2: "x"}, n
	fmt.Printf("%d", ys...)
	use(m)
	var vs = []any{2: "x"}
	fmt.Printf("%d", vs...)
	var a [2]any
	a = [2]any{}
	fmt.Printf("%d", a[:]...)
	var d arr2
	fmt.Printf("%d", d[:]...)
	d2 := arr2{1: "x"}
	fmt.Printf("%d", d2[:]...)
	var e [2]any
	e = [2]any{1: "x"}
	fmt.Printf("%d", e[:]...)
	f := [...]any{}
	fmt.Printf("%d", f[:]...)
	var g = [2]any{}
	fmt.Printf("%d", g[:]...)
	fmt.Printf("%d", (&[2]any{1: "x"})[:]...)
	fmt.Printf("%d", (&[2]any{"y", "x"})[:]...)
	h := []any{"x", 1: "y"}
	fmt.Printf("%d", h...)
	if b {
		j := []any{}
		fmt.Printf("%d", j...)
	}
}

func blanks() {
	p := new([2]any)
	_ = p
	fmt.Printf("%d", p[:]...)
	xs := []any{}
	_ = xs
	fmt.Printf("%d", xs...)
	q := []any{2: "x"}
	_ = q
	fmt.Printf("%d", q...)
	var r [2]any
	_ = r
	fmt.Printf("%d", r[:]...)
	var s [2]any
	_ = &s
	fmt.Printf("%d", s[:]...)
	var t [2]any
	_ = t[0]
	fmt.Printf("%d", t[:]...)
	u := new([2]any)
	v := u
	fmt.Printf("%d", v[:]...)
	fmt.Printf("%d", append([]any(nil), []any{}...)...)
}

func boxes(b bool) {
	var a any = "x"
	fmt.Printf("%d", a)
	var c any
	c = "x"
	fmt.Printf("%d", c)
	c = 1
	fmt.Printf("%d", c)
	p := &c
	fmt.Printf("%d", c)
	*p = "x"
	fmt.Printf("%d", c)
	var d any = "x"
	fmt.Printf("%d", d)
	use(&d)
	fmt.Printf("%d", d)
	var e any = "x"
	fmt.Printf("%d", e)
	func() { e = 1 }()
	fmt.Printf("%d", e)
	var f any = "x"
	if b {
		f = "y"
	}
	fmt.Printf("%d", f)
	var g any = "x"
	for b {
		fmt.Printf("%d", g)
	}
	for b {
		fmt.Printf("%d", g)
		g = g
	}
	var h error = err{}
	fmt.Printf("%d", h)
	var i fmt.Stringer = str{}
	fmt.Printf("%t", i)
	fmt.Printf("%t", any(i))
	fmt.Printf("%*d", a, 1)
	var j any = "x"
	if j == nil {
		fmt.Printf("%d", j)
	}
	fmt.Printf("%d", a.(string))
	k, ok := a.(string)
	fmt.Printf("%d %d", k, ok)
}

type err struct{ s string }

func (err) Error() string { return "" }

type str struct{ s string }

func (str) String() string { return "" }

func formats(b bool) {
	f := "%d"
	_ = fmt.Sprintf(f, "x")
	use(&f)
	_ = fmt.Sprintf(f, "x")
	g := "%d"
	_ = fmt.Sprintf(g, "x")
	func() { g = "%s" }()
	_ = fmt.Sprintf(g, "x")
	h := "%d"
	for b {
		_ = fmt.Sprintf(h, "x")
		h = h
	}
	_ = fmt.Sprintf("%"+"d", "x")
	const c = "%d"
	_ = fmt.Sprintf(c, "x")
	_ = fmt.Sprintf(c+c, "x", 1)
	_ = fmt.Sprintf("\xff%d", "x")
	_ = fmt.Sprintf("日本 %d %é", "x")
	var z string
	_ = fmt.Sprintf(z, "x")
	fmt.Fprintf(nil, f, "x")
	defer fmt.Printf(f, "x")
	defer func() { fmt.Printf("%d", "x") }()
}

type gen[T any] struct{ v T }

func (gen[T]) String() (t T) { return }

type gfmt[T any] struct{ v T }

func (gfmt[T]) Format(T, rune) {}

type list[T any] struct {
	head T
	next *list[T]
}

type grow[T any] struct {
	v T
	p *list[grow2[T]]
}

type grow2[T any] struct{ v []T }

type alias[T any] = map[string]T

func generics(a gen[string], b gen[int], c gfmt[fmt.State], d list[string], e grow[int], f alias[int], g alias[string], h []gen[string]) {
	fmt.Printf("%s", a)
	fmt.Printf("%s", b)
	fmt.Printf("%d", c)
	fmt.Printf("%d", d)
	fmt.Printf("%d", e)
	fmt.Printf("%s", e)
	fmt.Printf("%d", f)
	fmt.Printf("%s", g)
	fmt.Printf("%s", h)
	fmt.Printf("%d", h)
}

type base struct{ a int }

func (*base) String() string { return "" }

type byPtr struct{ *base }

type byVal struct{ base }

type two struct {
	str
	err
}

type both struct {
	str
	gen[string]
}

type ifacePtr struct{ p *fmt.Stringer }

type bytesT []byte

type bytesA [2]byte

type any2 interface{ any }

func embeds(a byPtr, b byVal, c two, d both, e ifacePtr, f *bytesT, g *bytesA, h *[]byte, i **str, j *any2, k *map[string]bytesT) {
	fmt.Printf("%s", a)
	fmt.Printf("%s", b)
	fmt.Printf("%s", &b)
	fmt.Printf("%s", c)
	fmt.Printf("%s", d)
	fmt.Printf("%s", e)
	fmt.Printf("%s", f)
	fmt.Printf("%s", g)
	fmt.Printf("%s", h)
	fmt.Printf("%s", i)
	fmt.Printf("%s", j)
	fmt.Printf("%s", k)
	fmt.Printf("%q %x", f, g)
	fmt.Printf("%x", g)
	fmt.Printf("%X", k)
}

func ranges(m map[string]int, xs []string, c chan bool) {
	for k, v := range m {
		fmt.Printf("%d %s", v, v)
		fmt.Printf("%d", k)
	}
	for i := range xs {
		defer fmt.Printf("%s", i)
	}
	for v := range c {
		go fmt.Printf("%d", v)
	}
	for i := range 3 {
		fmt.Printf("%s", i)
	}
	for v := range func(func(string) bool) {} {
		fmt.Printf("%d", v)
	}
}

type T struct{}

func (T) String() string { return fmt.Sprintf("%d", "x") }

func local() {
	type T struct{ b bool }
	fmt.Printf("%d", T{})
	type T2 = struct{ b bool }
	fmt.Printf("%d", T2{})
	fmt.Printf("%d", func(int, ...string) (a, b error) { return })
	fmt.Printf("%s", func(a int, b ...string) (c, d error) { return })
	fmt.Printf("%t", make(<-chan (<-chan int)))
	fmt.Printf("%s", [0]interface{ M() }{})
	fmt.Printf("%p", struct{ i interface{ M() } }{})
	fmt.Printf("%t", len("x"))
	fmt.Printf("%d", 1 == 2)
	fmt.Printf("%d", "a"+"b")
	fmt.Printf("%s", 1<<3)
	fmt.Printf("%s", 1i)
	fmt.Printf("%d", 'a'*2.0)
	fmt.Printf("%d", !true)
}

func keep(...any) {}

// The value that flows into the φ is another φ.
func nested(b bool, f func() bool) {
	var a any = "x"
	for b {
		for f() {
			fmt.Printf("%d", a)
			a = a
		}
		fmt.Printf("%d", a)
	}
	var n any = 1
	for b {
		if f() {
			for f() {
				fmt.Printf("%s", n)
				n = n
			}
		}
	}
}

// What was stored is itself a load.
func copies(s string, b bool) {
	var v any = s
	w := v
	fmt.Printf("%d", w)
	x := w
	fmt.Printf("%d", x)
	func() { v, w, x = 1, 2, 3 }()
	fmt.Printf("%d", x)

	z := "%d"
	g := z
	fmt.Printf(g, "x")
	keep(&z, &g)

	var p any = s
	q := p
	for b {
		fmt.Printf("%d", q)
		q = q
	}
	keep(&p)
}

// Nothing was stored.
func zeroFormat() {
	var format string
	fmt.Printf(format, 1)
	keep(&format)
	var other string
	fmt.Printf(other, 1)
	func() { other = "%d" }()
	fmt.Printf(other, 1)
	var a any
	fmt.Printf("%d", a)
	keep(&a)
}

func fields() {
	var s struct {
		f string
		a any
	}
	fmt.Printf(s.f, 1)
	s.f, s.a = "%d", "x"
	fmt.Printf(s.f, 1, 2)
	fmt.Printf("%d", s.a)
	t := struct{ a any }{"x"}
	fmt.Printf("%d", t.a)
	fmt.Printf("%d", struct{ a any }{"x"}.a)
	arr := [2]any{1, "x"}
	fmt.Printf("%d", arr[1])
}

func huge() {
	fmt.Printf("%[99999999999999999999]d", 1)
	fmt.Printf("%[99999999999999999999]*d", 1, 2)
	fmt.Printf("%[9223372036854775807]*d", 1, 2)
	fmt.Printf("%99999999999999999999d", 1)
}
