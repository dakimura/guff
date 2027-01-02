package never

import (
	"strings"
	"unsafe"
)

type T struct {
	a [4]int
	n struct{ b int }
}

func (*T) m()  {}
func (T) v()   {}
func top()     {}
func gen[P any](P) {}

func foreign(b bool) {
	f := strings.ToUpper
	if f == nil {
	}
	if b {
		f = strings.ToLower
	}
	if f != nil {
	}
	g := strings.ToUpper
	if b {
		g = func(s string) string { return s }
	}
	if g == nil {
	}
	if strings.ToUpper == nil {
	}
}

func exprs(t *T, b bool) {
	if t.m == nil {
	}
	if (*T).m == nil {
	}
	if T.v == nil {
	}
	h := (*T).m
	if h == nil {
	}
	i := gen[int]
	if i == nil {
	}
	if gen[int] == nil {
	}
	if (func() {}) == nil {
	}
	if (func() { println(b) }) == nil {
	}
	if new(int) == nil {
	}
	if (&T{}).a[:] == nil {
	}
	if []int{} == nil {
	}
	if map[int]int{} == nil {
	}
	s := t.a[:]
	if s == nil {
	}
	s2 := s[1:]
	if s2 == nil {
	}
	q := &t.n.b
	if q == nil {
	}
	loc := T{}
	q2 := &loc.n.b
	if q2 == nil {
	}
	q3 := &loc.a[2]
	if q3 == nil {
	}
	q4 := &loc.n
	if q4 == nil {
	}
	q5 := &(&T{}).n
	if q5 == nil {
	}
	q6 := &(loc)
	if q6 == nil {
	}
	q7 := loc.a[1:2:3]
	if q7 == nil {
	}
	q8 := unsafe.Pointer(&loc)
	if q8 == nil {
	}
	q9 := (*int)(&loc.a[0])
	if q9 == nil {
	}
	type P *T
	q10 := P(&T{})
	if q10 == nil {
	}
	q11 := append([]int{}, 1)
	if q11 == nil {
	}
	q12 := []byte("abc")
	if q12 == nil {
	}
	q13 := new(5)
	if q13 == nil {
	}
	q14 := new(len(s))
	if q14 == nil {
	}
}

func top2(b bool) {
	c := make(chan int)
	d := c
	if d == nil {
	}
	e, f := c, func() {}
	if e == nil {
	}
	if f == nil {
	}
	for i := 0; i < 3; i++ {
		if i > 1 {
			c = make(chan int, 2)
		}
		if c == nil {
		}
	}
	var nilf func()
	if nilf == nil {
	}
	nilf = top
	if nilf == nil {
	}
	for {
		if nilf != nil {
			break
		}
		nilf = func() {}
	}
	var fact func(int) int
	fact = func(n int) int { if fact == nil { }; return fact(n) }
	if fact == nil {
	}
	var arr [2]func()
	arr[0] = top
	if arr[0] == nil {
	}
	switch {
	case b:
		x := []int{1}
		if x == nil {
		}
	}
	go func(z []int) {
		if z == nil {
		}
		z = []int{2}
		if z == nil {
		}
	}(nil)
	var iface interface{ M() }
	if iface.M == nil {
	}
	im := iface.M
	if im == nil {
	}
	{
		nil := c
		if c == nil {
		}
	}
	if c == (nil) {
	}
	if (c) != nil && b {
	} else if c != nil {
	}
	const N = 3
	ss := make([]int, N)
	if ss == nil {
	}
	ss2 := make([]int, 2, N+1)
	if ss2 == nil {
	}
}

func iter(seq func(func(int) bool)) {
	c := make(chan int)
	for x := range seq {
		_ = x
		if c == nil {
		}
		d := make(chan int)
		if d == nil {
		}
	}
	if c == nil {
	}
}

func named() (c chan int, err error) {
	c = make(chan int)
	defer func() { c = nil }()
	if c == nil {
	}
	return
}

func labels(n int) {
again:
	c := make(chan int)
	if c == nil {
		goto again
	}
	switch c := make(chan int); n {
	case 1:
		if c == nil {
		}
	}
	func() {
		x := &n
		if x == nil {
		}
	}()
}

type U struct{ T }

func promoted(u *U) {
	x := &u.a
	if x == nil {
	}
	v := U{}
	y := &v.a
	if y == nil {
	}
	z := &v.n.b
	if z == nil {
	}
	f := u.m
	if f == nil {
	}
	if v.v == nil {
	}
}
func other2() {
	f := inOther
	if f == nil {
	}
	if true {
		f = inOther2
	}
	if f == nil {
	}
}
