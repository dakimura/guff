package typeswitch

type E struct{}

func (*E) Error() string { return "" }

var n int

func get() error           { n++; return (*E)(nil) }
func two() (int, error)    { n++; return 1, (*E)(nil) }

func sw(b bool) {
	err := get()
	switch err {
	case nil:
	}
	switch get() {
	case nil:
	default:
	}
	switch _, err := two(); err {
	case nil, err:
	}
	switch x := any(1); x {
	case 1, nil:
	}
	for err == nil {
		break
	}
	for err := get(); err != nil; {
		break
	}
	var es []error
	es = append(es, get())
	if es[0] == nil {
	}
	if err != nil && b {
	}
	var e2 error
	if b {
		e2 = err
	} else {
		e2 = err
	}
	if e2 == nil {
	}
	var e3 error
	for e3 = get(); e3 != nil; e3 = get() {
	}
	e4, ok := any(err).(error)
	if e4 == nil || ok {
	}
	switch e5 := err.(type) {
	case nil:
	case *E:
		_ = e5
	default:
		if e5 == nil {
		}
	}
	func() {
		if err := get(); err == nil {
		}
	}()
	if err := func() error { n++; return (*E)(nil) }(); err == nil {
	}
	if e := error(new(E)); e == nil {
	}
	if (error)(new(E)) == nil {
	}
	if interface{}(b) == nil {
	}
	if interface{ Error() string }(err) == nil {
	}
	if any(get()) == nil {
	}
	x := any(get())
	if x == nil {
	}
	func(e error) {
		if e == nil {
		}
	}(&E{})
	var arr [1]any
	arr[0] = 1
	if arr[0] == nil {
	}
	if any(nil) == nil {
	}
	if any((*E)(nil)) == nil {
	}
	if any(struct{}{}) == nil {
	}
	if any(two) == nil {
	}
	if any("x") == nil {
	}
	if any(&n) == nil {
	}
	if any(n) == nil {
	}
	if (any)(b && n > 1) == nil {
	}
	if any(E.x) == nil {
	}
	if any(E{}.x) == nil {
	}
}

func (E) x() {}

type M map[string]any

func seq(s func(func(int, error) bool)) error {
	for i, err := range s {
		if any(i) == nil {
		}
		if err == nil {
		}
		if e := get(); e != nil {
			return e
		}
	}
	return nil
}

func ret() (err error, k any) {
	k = 3
	if k == nil {
		return
	}
	if err = get(); err != nil {
		return err, nil
	}
	return get(), any(4)
}

func loop() {
	var k any = 1
	for k != nil {
		k = 2
	}
	var j any = "a"
	for i := 0; i < 2; i++ {
		if j == nil {
		}
	}
}

var pkgE = get()
var pkgB = pkgE == nil
var pkgC = map[string]bool{"a": get() == nil, "b": any(1) == nil}
var pkgD, pkgD2 = func() (bool, error) { _, e := two(); return e == nil, nil }()
var pkgF any = any(&E{}) != nil

func init() {
	if get() == nil {
	}
}

func init() {
	if e := any(3); e == nil {
	}
}

type S struct{ E }

func emb(s S, p *S) {
	if any(s.E) == nil {
	}
	if any(p.E) == nil {
	}
	if any(p.E.x) == nil {
	}
	if any(&p.E) == nil {
	}
	if any(*p) == nil {
	}
	if any([]int{1}[0:1]) == nil {
	}
	if any(M{"a": 1}["a"]) == nil {
	}
	var c complex128
	if any(real(c)) == nil {
	}
	var ptr *[3]int
	if any(len(ptr)) == nil {
	}
	if any(ptr[1]) == nil {
	}
	if any(ptr[:]) == nil {
	}
	if any([3]int(ptr[:])) == nil {
	}
	if any(string([]byte{1})) == nil {
	}
	if any("abc"[n]) == nil {
	}
	if any(^n) == nil {
	}
	if any(n<<2) == nil {
	}
	if any(new(int)) == nil {
	}
	v := struct{ a, b int }{1, 2}
	v.a = 3
	if any(v.a) == nil {
	}
	if any(v) == nil {
	}
	w := [2]int{}
	w[n] = 2
	if any(w[0]) == nil {
	}
	var z any
	z = w[1]
	if z == nil {
	}
	z, w[0] = 5, 6
	if z == nil {
	}
	const k = "a"
	var q = k
	z = q
	if z == nil {
	}
	z = q + q
	if z == nil {
	}
	q += "x"
	z = q
	if z == nil {
	}
	n++
	z = n
	if z == nil {
	}
	z = func() int { return 1 }
	if z == nil {
	}
	var u *E
	z = u
	if z == nil {
	}
	u = nil
	z = u
	if z == nil {
	}
}
