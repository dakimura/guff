package sa9008more

type T struct{ a int }

func (T) _(x any) {
	if x, ok := x.(int); ok {
	} else {
		println(x)
	}
}

func use(any) {}

func addrLater(x any) {
	if x, ok := x.(int); ok {
	} else {
		println(x)
		use(&x)
		println(x)
	}
}

func addrInThen(x any) {
	if x, ok := x.(int); ok {
		use(&x)
	} else {
		println(x)
	}
}

func blankAddr(x any) {
	if x, ok := x.(int); ok {
	} else {
		println(x)
		_ = &x
	}
}

func outer(x any) func() {
	return func() {
		if x, ok := x.(int); ok {
		} else {
			println(x)
			func() { println(x) }()
		}
	}
}

func structs(x any) {
	if x, ok := x.(T); ok {
	} else {
		use(x)
	}
	if x, ok := x.(T); ok {
	} else {
		println(x.a)
	}
	if x, ok := x.(*T); ok {
	} else {
		println(x.a)
		use(*x)
	}
	if x, ok := x.([]int); ok {
	} else {
		x = append(x, 1)
		println(x[0], len(x))
	}
	if x, ok := x.(map[int]int); ok {
	} else {
		println(x[0], len(x))
		x[1] = 2
	}
	if x, ok := x.(func()); ok {
	} else {
		x()
	}
}

func selfAssign(x any, n int) {
	if x, ok := x.(int); ok {
	} else {
		x += n
		println(x)
	}
	if x, ok := x.(int); ok {
	} else {
		x = x
		println(x)
	}
	if x, ok := x.(int); ok {
	} else {
		x, n = n, x
		println(x)
	}
}

func okUse(x any) {
	if x, ok := x.(int); ok {
	} else if !ok {
		println(x)
	}
	if ok, x := x.(int); x {
		println(ok)
	} else {
		println(ok)
	}
	if x, ok := x.(int); ok && true {
	} else {
		println(x)
	}
}

func switches(x any) {
	if x, ok := x.(int); ok {
	} else {
		switch x {
		case 1:
			println(x)
		}
		switch y := x; y {
		}
		for x < 3 {
			println(x)
			break
		}
		goto end
	end:
		println(x)
	}
}

func ifThenAssign(x any) {
	if x, ok := x.(int); ok {
		x = 3
		println(x)
	} else {
		println(x)
	}
}

func loops(xs []any) {
	for i := range xs {
		x := xs[i]
		for {
			if x, ok := x.(int); ok {
				break
			} else {
				println(x)
			}
		}
	}
}

func label(x any) {
	type K struct{ x int }
	if x, ok := x.(int); ok {
	} else {
		_ = K{x: x}
		_ = map[int]int{x: x}
	}
}
