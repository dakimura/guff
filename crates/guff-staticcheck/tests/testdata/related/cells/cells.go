package cells

type S struct{ x int }

func a() {
	s := new(S)
	u := &s.x
	v := &u
	if v == nil {
	}
}

func b(n int) {
	k := n + 1
	v := &k
	if v == nil {
	}
	k2 := S{}
	v2 := &k2
	if v2 == nil {
	}
	k3, k4 := 1, n
	v3 := &k3
	if v3 == nil {
	}
	v4 := &k4
	if v4 == nil {
	}
	k5 := &k4
	v5 := &k5
	if v5 == nil {
	}
	k6 := &s1.x
	v6 := &k6
	if v6 == nil {
	}
	for i := 0; i < 3; i++ {
		v7 := &i
		if v7 == nil {
		}
	}
	k8, _ := any(n).(int)
	v8 := &k8
	if v8 == nil {
	}
	var x9 any = &k8
	_ = x9 == nil
	x9 = &u9
	_ = x9 == nil
	u10 := &n
	x9 = &u10
	_ = x9 == nil
	u11 := &(S{}).x2().x
	x9 = &u11
	_ = x9 == nil
	switch y := x9.(type) {
	case int:
		v9 := &y
		if v9 == nil {
		}
	}
}

func (S) x2() *S { return nil }

func res(p, q int) (r int, e error) {
	v := &r
	if v == nil {
	}
	w := &p
	if w == nil {
	}
	var z any = &e
	_ = z == nil
	func(a int) {
		z := &a
		if z == nil {
		}
		z2 := &p
		if z2 == nil {
		}
	}(1)
	return
}

var s1 S
var u9 int
