package sa4031more

type T struct{ a [2]int; m map[int]int }

func use(any) {}

func addr() {
	c := make(chan int)
	if c == nil {
	}
	use(&c)
	if c == nil {
	}
	d := make(chan int)
	_ = &d
	if d == nil {
	}
	e := make(chan int)
	defer func() { e = nil }()
	if e == nil {
	}
}

func (T) _() {
	c := make(chan int)
	if c == nil {
	}
}

var v = func() {
	c := make(chan int)
	if c == nil {
	}
}

type G[P any] struct{ p P }

func (g *G[P]) m(n int) {
	c := make([]P, n)
	if c == nil {
	}
	p := &g.p
	if p == nil {
	}
	q := new(G[P])
	if q == nil {
	}
	r := &q.p
	if r == nil {
	}
}

func more(n int, b bool) {
	a := &T{m: map[int]int{}}
	if a == nil {
	}
	s := (make([]int, n))
	if s == nil {
	}
	var x, y = []int{1}, map[int]int{1: 1}
	if x == nil {
	}
	if y == nil {
	}
	z := a.a[:1]
	if z == nil {
	}
	w := &T{}
	if b {
		w = new(T)
	}
	if w == nil {
	}
	for i, v := range x {
		p := &i
		if p == nil {
		}
		q := &v
		if q == nil {
		}
	}
	r := &n
	if r == nil {
	}
	f := func() {}
	if b {
		f = func() { println(n) }
	}
	if f == nil {
	}
	h := T.meth3
	if h == nil {
	}
	k := make([]int, 2, 3)
	if k == nil {
	}
	var arr [3]int
	l := arr[:]
	if l == nil {
	}
	if o := new(int); o == nil {
	}
	var e error
	_ = e
	u := make([]int, 3)[1:]
	if u == nil {
	}
	switch {
	case c() == nil:
	}
	t, tt := make(chan int), &T{}
	if t == nil || tt == nil {
	}
	if t == nil {
	}
	if tt != nil {
	}
	lit := &struct{ a int }{1}
	if lit == nil {
	}
	se := []T{
		{},
	}
	if se == nil {
	}
	vari := func(xs ...int) {
		if xs == nil {
		}
	}
	vari()
}

func c() chan int { return nil }

func (*T) meth() {}

func (T) meth3() {}

func (*T) meth2x() {}
