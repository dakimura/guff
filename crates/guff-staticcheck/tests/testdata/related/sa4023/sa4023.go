package sa4023

import "example.com/sa4023/dep"

type E struct{}

func (*E) Error() string { return "" }

type V struct{}

func (V) Error() string { return "" }

var n int

func get() error { n++; return (*E)(nil) }

func two() (int, error) { n++; return 1, (*E)(nil) }

func many() (a, b, c error) { n++; return nil, (*E)(nil), (*E)(nil) }

type R struct{}

func (R) get() error           { n++; return (*E)(nil) }
func (r *R) pget() (int, error) { n++; return 1, (*E)(nil) }

type G[T any] struct{}

func (G[T]) get() error { n++; return (*E)(nil) }

func gen[T any]() error { n++; return (*E)(nil) }

func calls(r R, p *R) {
	_ = get() == nil
	err := get()
	if err != nil {
	}
	if err := get(); err != nil {
	}
	_, err2 := two()
	_ = err2 == nil
	a, b, c := many()
	_, _, _ = a == nil, b == nil, c != nil
	_ = r.get() == nil
	_, e := p.pget()
	_ = e == nil
	_ = otherFile() == nil
	_ = dep.Get() == nil
	_, d := dep.Two()
	_ = d == nil
	_ = dep.R{}.Get() == nil
	_ = (&dep.R{}).PGet() == nil
	_ = G[int]{}.get() == nil
	_ = gen[int]() == nil
	_ = (get()) == nil
	_ = R.get(r) == nil
	f := get
	_ = f() == nil
	m := r.get
	_ = m() == nil
	_ = nil == get()
	_ = err ==
		nil
	_ = r.
		get() == nil
}

func phi(b bool) {
	err := get()
	for i := 0; i < 3; i++ {
		_ = err == nil
	}
	if b {
		err = get()
	}
	_ = err == nil
}

func boxed(p *E, v V, i int, arr [3]int) {
	var x any = p
	_ = x == nil
	x = v
	_ = x == nil
	x = 1
	_ = x == nil
	x = "a" + "b"
	_ = x == nil
	x = i + 1
	_ = x == nil
	x = -i
	_ = x == nil
	x = arr
	_ = x == nil
	x = arr[1]
	_ = x == nil
	x = arr[:]
	_ = x == nil
	x = &E{}
	_ = x == nil
	x = V{}
	_ = x == nil
	x = func() {}
	_ = x == nil
	x = boxed
	_ = x == nil
	x = newE()
	_ = x == nil
	x = make(map[int]int)
	_ = x == nil
	x = map[int]int{}
	_ = x == nil
	x = []int{1}
	_ = x == nil
	x = make(chan int)
	_ = x == nil
	x = new(int)
	_ = x == nil
	x = &i
	_ = x == nil
	x = n
	_ = x == nil
	x = (*E)(nil)
	_ = x == nil
	x = int64(i)
	_ = x == nil
	x = string(rune(i))
	_ = x == nil
	x = i > 3
	_ = x == nil
	x = *p
	_ = x == nil
	x = p.Error
	_ = x == nil
	x = [2]int{1, 2}
	_ = x == nil
	x = struct{ a int }{i}
	_ = x == nil
	x = struct{ a int }{i}.a
	_ = x == nil
	x = (i)
	_ = x == nil
	x = <-make(chan int)
	_ = x == nil
	x = len(arr)
	_ = x == nil
	x = i > 1 && i < 3
	_ = x == nil
	x = map[int]int{}[1]
	_ = x == nil
}

func newE() *E { return nil }

type st struct{ f int; p *E }

func more(s st, ps *st, a any, b bool) {
	var x any = s.f
	_ = x == nil
	x = ps.p
	_ = x == nil
	x = a.(int)
	_ = x == nil
	v, ok := a.(int)
	x = v
	_ = x == nil
	x = ok
	_ = x == nil
	var z int
	x = z
	_ = x == nil
	z++
	x = z
	_ = x == nil
	if b {
		z = 4
	}
	x = z
	_ = x == nil
	var e1 error = &E{}
	_ = e1 == nil
	_ = error(&E{}) == nil
	_ = any(1) == nil
	_ = any(s) != nil
	const c = 3
	x = c
	_ = x == nil
	for i, q := range []int{1} {
		x = i
		_ = x == nil
		x = q
		_ = x == nil
	}
	for r := range "abc" {
		x = r
		_ = x == nil
	}
	x, y := 1, any(2)
	_, _ = x, y == nil
	i, j := any(s.f), any(p2())
	_, _ = i == nil, j == nil
}

func p2() *E { return nil }

func escaped() func() {
	var q int
	x := any(q)
	_ = x == nil
	fn := func() { q++; _ = any(q) == nil }
	x = q
	_ = x == nil
	x = fn
	_ = x == nil
	return fn
}

func typeParam[T int | string, P *E, U any](t T, p P, u U) {
	var x any = t
	_ = x == nil
	x = p
	_ = x == nil
	x = u
	_ = x == nil
	var zero T
	x = zero
	_ = x == nil
}

func named() (x any) {
	x = 1
	_ = x == nil
	return
}

func (r R) recv() bool { return any(r) == nil }

func (r *R) precv() bool { var x any = r; return x == nil }

func param(xs ...int) { _ = any(xs) == nil }
