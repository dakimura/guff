// Package calls holds expressions: what is compared, how it is printed, and
// how deep a rule looks for it.
package calls

import (
	"bytes"
	"fmt"
	"os"
	"strings"
)

type box struct {
	a    []int
	flag bool
}

func (b *box) get() int     { return len(b.a) }
func (*box) save() error    { return nil }
func (*box) pair() (int, error) { return 0, nil }

type myErr struct{}

func (myErr) Error() string { return "" }

type aliasErr = error

func sub() error       { return nil }
func mine() myErr      { return myErr{} }
func aliased() aliasErr { return nil }
func none()            {}

func constantLogical(a, b int, i any, m map[string]int, f func(int) int) {
	_ = a == a
	_ = (a) == a
	_ = i.(int) == i.(int)
	_ = box{flag: true}.flag == box{flag: true}.flag
	_ = m["a"] >= m["a"]
	_ = f(a) != f(a)
	_ = func() int { return 1 }() == func() int { return 1 }()
	_ = []int{1}[0] < []int{1}[0]
	_ = []int{1, 2}[a:][0] > []int{1, 2}[a:][0]
	_ = a+b == a+b
	_ = -a <= -a
	_ = *(&a) == *(&a) && *(&a) == *(&a)
	_ = a == b
}

func unchecked(i any, ch chan any, pa *any) (int, int) {
	x := i.(int)
	x = (i.(int))
	x, _ = i.(int)
	x, ok := i.(int)
	_ = ok
	_ = i.([]struct{ a, b int })
	_ = i.(interface {
		M()
	})
	if i.(int) == 1 {
	}
	if (i.(int) == 1) {
	}
	if i.(int) == 1 && x == 2 {
	}
	switch i.(int) {
	case i.(int):
	case i.(int) + 1, (i.(int)):
	}
	switch (i.(int)) + x {
	}
	for range i.([]int) {
	}
	for range (i.([]int)) {
	}
	ch <- i.(int)
	ch <- (i.(int))
	switch i.(type) {
	}
	work((*pa).(int), i.(int))
	return i.(int), (i.(int))
}

func work(...any) {}

func unhandled(b *box, w *os.File) {
	sub()
	(sub())
	mine()
	aliased()
	none()
	b.save()
	b.pair()
	(b).save()
	(*box).save(b)
	func() error { return nil }()
	func() error {
		return nil
	}()
	func() { sub() }()
	work(func() { sub() })
	go sub()
	go func() { b.save() }()
	defer b.save()
	defer func() { sub() }()
	fs := []func() error{sub}
	fs[0]()
	var buf bytes.Buffer
	var sb strings.Builder
	fmt.Fprintf(&buf, "x")
	fmt.Fprintf(&sb, "x")
	fmt.Fprintf(w, "x")
	fmt.Fprintln(&buf, "x")
	fmt.Println("x")
	buf.WriteString("x")
	if sub() != nil {
		sub()
	}
	b.get()
}

func operands(a bool, s []int, f func() bool, g func(int) int) {
	_ = f() && a
	_ = a && f()
	_ = f() || a || f()
	_ = f() && len(s) > 0
	_ = g(1) == 1 && len(s) == 1
	_ = (f()) && a
	_ = func() bool { return true }() && a
	_ = g(len(s)) > 0 && s[0] == 1
	if f() && a || a {
	}
	{
		len := func([]int) bool { return true }
		_ = f() && len(s)
		_ = len(s) && a
	}
}

type (
	text  string
	texts = string
	code  int
	runes rune
)

func stringOfInt(n int, r rune, b byte, u uint16, c code, rs runes) {
	_ = string(n)
	_ = text(n)
	_ = texts(u)
	_ = string(r)
	_ = string(b)
	_ = text(b)
	_ = string(c)
	_ = string(rs)
	_ = (string)(n)
	_ = (text)(c)
	_ = string(65)
	_ = text('a')
}
