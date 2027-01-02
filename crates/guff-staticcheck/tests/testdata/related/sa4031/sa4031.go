package sa4031

type S struct{ f [3]int; g int }

func top() {}

func shapes(b bool, arr [3]int, ps *S) {
	c := make(chan int)
	if c == nil {
	}
	m := make(map[int]int)
	if m == nil {
	}
	ml := map[int]int{}
	if ml == nil {
	}
	mv := map[int]int{1: 2}
	if mv != nil {
	}
	s := make([]int, 3)
	if s == nil {
	}
	sn := make([]int, len(arr)*ps.g)
	if sn == nil {
	}
	sl := []int{1, 2}
	if sl == nil {
	}
	se := []int{}
	if se == nil {
	}
	p := new(int)
	if p == nil {
	}
	q := &S{}
	if q == nil {
	}
	var x int
	r := &x
	if r == nil {
	}
	f := top
	if f == nil {
	}
	g := func() {}
	if g == nil {
	}
	h := func() { println(b) }
	if h == nil {
	}
	sa := arr[:]
	if sa == nil {
	}
	loc := [3]int{}
	sb := loc[1:]
	if sb == nil {
	}
	fa := &q.f
	if fa == nil {
	}
	fb := &ps.f
	if fb == nil {
	}
	sc := s[1:]
	if sc == nil {
	}
	if top == nil {
	}
	if make([]int, 1) == nil {
	}
	if (c) == nil {
	}
	if (c == nil) {
	}
	mm := q.m
	if mm == nil {
	}
	ia := &loc[1]
	if ia == nil {
	}
	pp := &[]int{1}
	if pp == nil {
	}
	if q.f[:] == nil {
	}
	if nil == c {
	}
	if c == nil && b {
	}
}

func (s *S) m() {}

func merged(b bool) {
	var c chan int
	if b {
		c = make(chan int)
	} else {
		c = make(chan int, 1)
	}
	if c == nil {
	}
	var d chan int
	if b {
		d = make(chan int)
	}
	if d == nil {
	}
	f := top
	if b {
		f = func() {}
	}
	if f == nil {
	}
	p := new(int)
	for i := 0; i < 3; i++ {
		if p == nil {
		}
		p = &i
	}
}

func (s *S) method() {
	c := make(chan int)
	if c == nil {
	}
	if x := (make(map[int]int)); x != nil {
	}
}

func closure() {
	c := make(chan int)
	func() {
		if c == nil {
		}
		d := make(chan int)
		if d == nil {
		}
	}()
}

type C chan int

func gen[T any]() {
	s := make([]T, 1)
	if s == nil {
	}
	n := C(make(chan int))
	if n == nil {
	}
	var i interface{} = new(T)
	if i == nil {
	}
}

var gv = make(chan int)

func global() {
	if gv == nil {
	}
	var a, b = make(chan int), new(int)
	if a == nil || b == nil {
	}
	if a == nil {
	} else if b == nil {
	}
}

func _() {
	c := make(chan int)
	if c == nil {
	}
}

func fwd(b bool) (r []int) {
	r = make([]int,
		3)
	if r == nil {
	}
	r = append(r, 1)
	if r == nil {
	}
	return
}
