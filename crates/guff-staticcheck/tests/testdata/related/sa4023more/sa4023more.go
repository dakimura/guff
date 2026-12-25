package sa4023more

import "example.com/dep"

type E struct{}

func (*E) Error() string { return "" }

var n int

func get() error { n++; return (*E)(nil) }

func two() (int, error) { n++; return 1, (*E)(nil) }

type G[T any] struct{ v T }

func (G[T]) get() error { n++; return (*E)(nil) }

func (g G[T]) call() bool { return g.get() == nil }

type I interface{ get() error }

func inst(g G[int], i I) {
	_ = g.get() == nil
	_ = i.get() == nil
	_ = dep.Gen[int]() == nil
	_ = dep.G[int]{}.M() == nil
	f := g.get
	_ = f() == nil
	h := func() error { n++; return (*E)(nil) }
	_ = h() == nil
}

func use(any) {}

func captured() {
	err := get()
	_ = err == nil
	defer func() { err = nil }()
	_ = err == nil
	use(&err)
	_ = err == nil
}

func addr() {
	var x any = 1
	_ = x == nil
	x = &E{}
	_ = x == nil
	use(&x)
	_ = x == nil
	x = 2
	_ = x == nil
	y := any(3)
	_ = &y
	_ = y == nil
}

func namedResult() (err error) {
	defer func() { recover() }()
	err = get()
	_ = err == nil
	return nil
}

func named2() (err error) {
	err = get()
	if err == nil {
		return
	}
	return nil
}

var a, err2 = two()

var pk = func() bool { _, err := two(); return err != nil }

var pj = any(3) == nil

var ph any = 4

func specs(b bool) {
	var a, err = two()
	_, _ = a, err == nil
	var (
		c, d = 1, any(5)
		e    any
	)
	_, _ = c, d == nil
	e = 6
	_ = e == nil
	var s dep.S
	e = s.F
	_ = e == nil
	e = s.P
	_ = e == nil
	e = dep.N
	_ = e == nil
	e = dep.Fn
	_ = e == nil
	e = dep.Fn == nil
	_ = e == nil
	e = (*dep.E)(nil)
	_ = e == nil
	e = mk().v
	_ = e == nil
	e = mk().p.v
	_ = e == nil
	e = arr()[1]
	_ = e == nil
	e = []int{1}[0]
	_ = e == nil
	e = [...]int{1, 2}[c]
	_ = e == nil
	e = string("x")
	_ = e == nil
	e = []byte("x")
	_ = e == nil
	e = any(any(7))
	_ = e == nil
	e = error(&E{})
	_ = e == nil
	z := 8
	e = z
	_ = e == nil
	z = 9
	e = z
	_ = e == nil
	e = int64(z)
	_ = e == nil
	var w float64
	e = w
	_ = e == nil
	e = int(w)
	_ = e == nil
	z += 2
	e = z
	_ = e == nil
	z--
	e = z
	_ = e == nil
	z, w = 11, 12
	e = z
	_ = e == nil
	z, ok := e.(int)
	e = z
	_ = e == nil
	m := map[int]int{}
	z, ok = m[1]
	e = ok
	_ = e == nil
	e = z
	_ = e == nil
	ch := make(chan int)
	z, ok = <-ch
	e = z
	_ = e == nil
	select {
	case z := <-ch:
		e = z
		_ = e == nil
	case z, ok = <-ch:
		e = z
		_ = e == nil
	}
	for i := range 3 {
		e = i
		_ = e == nil
	}
	for i := range ch {
		e = i
		_ = e == nil
	}
	for k, v := range m {
		e = k
		_ = e == nil
		e = v
		_ = e == nil
	}
	for i, v := range [2]int{} {
		e = i
		_ = e == nil
		e = v
		_ = e == nil
	}
	for i := 0; i < 2; i++ {
		e = i
		_ = e == nil
	}
	e = !b
	_ = e == nil
	e = b || ok
	_ = e == nil
	e = min(z, 3)
	_ = e == nil
	e = append([]int{}, 1)
	_ = e == nil
	e = m
	_ = e == nil
	e = gen[int]
	_ = e == nil
	e = gen[int](1)
	_ = e == nil
	e = G[int].get
	_ = e == nil
	if e := any(z); e == nil {
	}
	switch x := e.(type) {
	case int:
		e = x
		_ = e == nil
	case int8, int16:
		_ = x == nil
	}
	type T struct{ a, b any }
	t := T{a: 1, b: z}
	_ = t.a == nil
	_ = any(t) == nil
	e = func() int { return 1 }()
	_ = e == nil
	e = *new(int)
	_ = e == nil
	e = &m
	_ = e == nil
	p := new(int)
	e = *p
	_ = e == nil
	e = dep.Gen[int]
	_ = e == nil
	arr2, sl, i := [2]int{}, []int{1}, 0
	for i, v := range arr2 {
		e = v
		_ = e == nil
		e = arr2[i]
		_ = e == nil
	}
	for _, v := range sl {
		e = v
		_ = e == nil
	}
	for _, v := range &arr2 {
		e = v
		_ = e == nil
	}
	for _, i = range sl {
	}
	e = i
	_ = e == nil
	for _, r := range "x" {
		e = r
		_ = e == nil
	}
	select {
	case v := <-ch:
		e = v
		_ = e == nil
	}
	select {
	case v, ok := <-ch:
		e = v
		_ = e == nil
		e = ok
		_ = e == nil
	}
	select {
	case v, ok := (<-ch):
		e = v
		_ = e == nil
		e = ok
		_ = e == nil
	default:
	}
	var q, r = 1, 2
	if b {
		q, r = 3, 4
	}
	e = q
	_ = e == nil
	e = r
	_ = e == nil
	switch y := e.(type) {
	case int:
		if b {
			y = 5
		}
		e = y
		_ = e == nil
	}
	e = -(z)
	_ = e == nil
	e = (z + 1)
	_ = e == nil
	e = z +
		1
	_ = e == nil
}

func mk() (r struct {
	v int
	p *G[int]
}) {
	r.p = &G[int]{}
	return
}

func arr() []int { return nil }

func gen[T any](x T) T { return x }

func (*E) ptr() {}

func typeswitch(p *E) {
	var x any = p.ptr
	_ = x == nil
	x = (*E).ptr
	_ = x == nil
	x = struct{ E }{}
	_ = x == nil
	x = [2]E{}
	_ = x == nil
	x = &[2]E{}
	_ = x == nil
	x = E{}
	_ = x == nil
}
