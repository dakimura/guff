package split

func use(int) {}

func a(n int) {
	k := n + 1
	use(k)
	p := &k
	if p == nil {
	}
}

func b(n int) {
	k := n + 1
	use(k)
	var z any = &k
	_ = z == nil
}

func c(n int) {
	k, m := n, 2
	use(k + m)
	p, q := &k, &m
	if p == nil {
	}
	if q == nil {
	}
	k = 3
	println(*p, *q)
}

func d() {
	var e struct{ f int }
	println(e.f)
	p := &e
	if p == nil {
	}
	q := &e.f
	if q == nil {
	}
	func() { e.f = 1 }()
}

func e(xs []int) {
	for _, x := range xs {
		use(x)
		p := &x
		if p == nil {
		}
		*p = 2
	}
	use(xs[0])
	r := &xs
	if r == nil {
	}
}

func f() (n int) {
	use(n)
	p := &n
	if p == nil {
	}
	var z any = p
	_ = z == nil
	return
}

func g(n int) {
	use(n)
	p := &n
	if p == nil {
	}
	*p = 1
}
