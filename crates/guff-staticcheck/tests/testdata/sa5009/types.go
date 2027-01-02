// Package types has one operand type per arm of SA5009's type check.
package types

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"time"
	"unsafe"
)

type (
	aliasInt  = int
	aliasAny  = any
	namedInt  int
	namedStr  string
	namedByte byte
	namedAny  any
	namedPtr  *int
	namedSl   []float64
	namedMap  map[string]int
	namedFn   func()
	emptySt   struct{}
	aliasStr  = string
)

type valStringer struct{ n int }

func (valStringer) String() string { return "" }

type ptrStringer struct{ n int }

func (*ptrStringer) String() string { return "" }

type aliasStringer struct{ n int }

func (aliasStringer) String() aliasStr { return "" }

type badStringer struct{ n int }

func (badStringer) String() int { return 0 }

type badStringer2 struct{ n int }

func (badStringer2) String(int) string { return "" }

type namedRes struct{ n int }

func (namedRes) String() namedStr { return "" }

type fieldStringer struct{ String string }

type fieldFormat struct {
	Format string
	n      int
}

type ptrError struct{ n int }

func (*ptrError) Error() string { return "" }

type looseFormatter struct{ c chan int }

func (looseFormatter) Format(a, b int) {}

type badFormatter struct{ c chan int }

func (badFormatter) Format(a, b int) int { return 0 }

type badFormatter1 struct{ c chan int }

func (badFormatter1) Format(a int) {}

type ptrFormatter struct{ c chan int }

func (*ptrFormatter) Format(fmt.State, rune) {}

type embedded struct{ valStringer }

type embedsIface struct{ fmt.Stringer }

type node struct {
	next *node
	kids []*node
	m    map[string]node
	v    int
}

type gen[T any] struct {
	v    T
	next *gen[T]
}

type wrap struct {
	a gen[int]
	b gen[string]
}

type deep struct {
	a, b struct{ x, y []map[string][2]bool }
}

func basics(b byte, r rune, u uint8, i32 int32, ip uintptr, c chan int, up unsafe.Pointer) {
	fmt.Printf("%s", b)
	fmt.Printf("%s", r)
	fmt.Printf("%s", u)
	fmt.Printf("%s", i32)
	fmt.Printf("%s", 'x')
	fmt.Printf("%s", 1)
	fmt.Printf("%s", 1.5)
	fmt.Printf("%s", true)
	fmt.Printf("%d", "s")
	fmt.Printf("%d", nil)
	fmt.Printf("%s", nil)
	fmt.Printf("%t", ip)
	fmt.Printf("%d", c)
	fmt.Printf("%s", c)
	fmt.Printf("%p", c)
	fmt.Printf("%x", up)
	fmt.Printf("%p", up)
	fmt.Printf("%s", up)
	fmt.Printf("%d", up)
	fmt.Printf("%e", up)
	fmt.Printf("%b", true)
	fmt.Printf("%o", "s")
	fmt.Printf("%O", "s")
	fmt.Printf("%O", 1)
	fmt.Printf("%U", "s")
	fmt.Printf("%X", true)
	fmt.Printf("%x", 1.5)
	fmt.Printf("%c", "s")
	fmt.Printf("%q", true)
	fmt.Printf("%q", 1.5)
	fmt.Printf("%T %v", c, c)
}

func unknown(c chan int) {
	fmt.Printf("%w", 1)
	fmt.Printf("%z %y %a %A %Z %i", c, c, c, c, c, c)
	_ = fmt.Errorf("%w", errors.New("x"))
	_ = fmt.Errorf("%w %d", 1, "s")
}

func named(i namedInt, s namedStr, by namedByte, a namedAny, p namedPtr, sl namedSl, m namedMap, f namedFn, e emptySt) {
	fmt.Printf("%s %d", i, i)
	fmt.Printf("%d", s)
	fmt.Printf("%s", by)
	fmt.Printf("%s", a)
	fmt.Printf("%d", p)
	fmt.Printf("%s", p)
	fmt.Printf("%p", p)
	fmt.Printf("%f", sl)
	fmt.Printf("%d", sl)
	fmt.Printf("%p", sl)
	fmt.Printf("%d", m)
	fmt.Printf("%s", m)
	fmt.Printf("%p", m)
	fmt.Printf("%s", f)
	fmt.Printf("%d", f)
	fmt.Printf("%p", f)
	fmt.Printf("%p", e)
	fmt.Printf("%d %s %t", e, e, e)
}

func aliases(i aliasInt, a aliasAny, pa *any, pal *aliasAny, pn *namedAny, pe *error, pi *interface{}, ps *fmt.Stringer) {
	fmt.Printf("%s", i)
	fmt.Printf("%s", a)
	fmt.Printf("%s", pa)
	fmt.Printf("%d", pa)
	fmt.Printf("%t", pa)
	fmt.Printf("%p", pa)
	fmt.Printf("%s", pal)
	fmt.Printf("%s", pn)
	fmt.Printf("%t", pn)
	fmt.Printf("%s", pe)
	fmt.Printf("%t", pe)
	fmt.Printf("%s", pi)
	fmt.Printf("%t", pi)
	fmt.Printf("%s", ps)
	fmt.Printf("%e", ps)
}

func pointers(p *int, ps *string, pp **int, psl *[]int, pst *[]string, pm *map[string]int, pa *[2]int, pch *chan int, pf *func(), pb *bool) {
	fmt.Printf("%d %d %d %d %d %d %d %d", p, ps, pp, psl, pst, pm, pa, pch)
	fmt.Printf("%d", pf)
	fmt.Printf("%s", p)
	fmt.Printf("%s", ps)
	fmt.Printf("%s", pp)
	fmt.Printf("%s", psl)
	fmt.Printf("%s", pst)
	fmt.Printf("%s", pm)
	fmt.Printf("%s", pa)
	fmt.Printf("%s", pch)
	fmt.Printf("%s", pf)
	fmt.Printf("%t", pb)
	fmt.Printf("%t", p)
	fmt.Printf("%f", p)
	fmt.Printf("%c", p)
	fmt.Printf("%q", ps)
	fmt.Printf("%U", ps)
	fmt.Printf("%p %p", p, pp)
	fmt.Printf("%v %T", p, pp)
}

func methods(v valStringer, p ptrStringer, a aliasStringer, b badStringer, b2 badStringer2, n namedRes, f fieldStringer, ff fieldFormat, e ptrError) {
	fmt.Printf("%s %s %q %x %X", v, &v, v, v, v)
	fmt.Printf("%d %t", v, v)
	fmt.Printf("%s", p)
	fmt.Printf("%s", &p)
	fmt.Printf("%s", a)
	fmt.Printf("%s", b)
	fmt.Printf("%s", b2)
	fmt.Printf("%s", n)
	fmt.Printf("%s", f)
	fmt.Printf("%s", ff)
	fmt.Printf("%s", e)
	fmt.Printf("%s", &e)
	fmt.Printf("%d", &e)
	fmt.Printf("%t", &e)
	pp := &v
	fmt.Printf("%s", &pp)
	fmt.Printf("%s", embedded{})
	fmt.Printf("%s", embedsIface{})
	fmt.Printf("%d", embedsIface{})
	fmt.Printf("%t", embedsIface{})
	fmt.Printf("%s", []ptrStringer{})
	fmt.Printf("%s", []*ptrStringer{})
	fmt.Printf("%s", map[valStringer]*ptrError{})
	fmt.Printf("%s", map[valStringer]ptrError{})
}

func formatters(l looseFormatter, b badFormatter, b1 badFormatter1, p ptrFormatter) {
	fmt.Printf("%t", l)
	fmt.Printf("%t", b)
	fmt.Printf("%t", b1)
	fmt.Printf("%t", p)
	fmt.Printf("%t", &p)
	fmt.Printf("%t", []looseFormatter{})
	fmt.Printf("%t", []badFormatter{})
}

func composite(n node, pn *node, w wrap, d deep, g gen[bool]) {
	fmt.Printf("%d", n)
	fmt.Printf("%s", n)
	fmt.Printf("%d", pn)
	fmt.Printf("%x", n)
	fmt.Printf("%d", w)
	fmt.Printf("%x", w)
	fmt.Printf("%t", d)
	fmt.Printf("%d", d)
	fmt.Printf("%t", g)
	fmt.Printf("%d", g)
	fmt.Printf("%d", []string{"a"})
	fmt.Printf("%d", [2]string{})
	fmt.Printf("%d", [2][]*string{})
	fmt.Printf("%s", [2][]*string{})
	fmt.Printf("%d", map[string]int{})
	fmt.Printf("%d", map[int]string{})
	fmt.Printf("%d", map[int][]int{})
	fmt.Printf("%d", struct {
		a int
		b any
	}{})
	fmt.Printf("%d", struct {
		a int
		b string `json:"b"`
	}{})
	fmt.Printf("%d", []any{"x"})
	fmt.Printf("%d", []chan string{})
	fmt.Printf("%s", []chan string{})
	fmt.Printf("%d", []func(){})
	fmt.Printf("%p", []int{})
	fmt.Printf("%p", [][]int{})
	fmt.Printf("%p", struct{ p *int }{})
	fmt.Printf("%d", [][]byte{})
	fmt.Printf("%s", [][]byte{})
	fmt.Printf("%s", [][2]byte{})
	fmt.Printf("%s", []namedByte{})
	fmt.Printf("%s", [][]namedByte{})
	fmt.Printf("%s", [2]namedByte{})
	fmt.Printf("%s", []rune{})
	fmt.Printf("%s", &[]byte{})
	fmt.Printf("%q", []rune("a"))
	fmt.Printf("%t", []byte{})
	fmt.Printf("%x", []bool{})
	fmt.Printf("%x", []unsafe.Pointer{})
	fmt.Printf("%e", []complex128{})
}

func other(d time.Duration, t time.Time, m time.Month, b *bytes.Buffer, bb bytes.Buffer, r io.Reader, w *io.SectionReader) {
	fmt.Printf("%d %s", d, d)
	fmt.Printf("%f", d)
	fmt.Printf("%d", t)
	fmt.Printf("%s %t", m, m)
	fmt.Printf("%s", b)
	fmt.Printf("%s", bb)
	fmt.Printf("%d", bb)
	fmt.Printf("%s", r)
	fmt.Printf("%t", w)
	fmt.Printf("%d", w)
	fmt.Printf("%s", time.Now)
}

type intish interface{ ~int | ~int64 }

type strIntish interface {
	~int
	String() string
}

func generic[T any, I intish, S strIntish, P interface{ *int | *string }](t T, i I, s S, p P, pt *T, pi *I, ps *S, st []T, si []I, sp []P, g gen[I], c chan T) {
	fmt.Printf("%d %s", t, t)
	fmt.Printf("%d %s", i, i)
	fmt.Printf("%d %s", s, s)
	fmt.Printf("%d %p", p, p)
	fmt.Printf("%d", pt)
	fmt.Printf("%s", pt)
	fmt.Printf("%s", pi)
	fmt.Printf("%d", pi)
	fmt.Printf("%s", ps)
	fmt.Printf("%t", ps)
	fmt.Printf("%d", st)
	fmt.Printf("%s", st)
	fmt.Printf("%s", si)
	fmt.Printf("%d", sp)
	fmt.Printf("%s", g)
	fmt.Printf("%s", c)
}

var _ = generic[int, int, valInt, *int]

type valInt int

func (valInt) String() string { return "" }
