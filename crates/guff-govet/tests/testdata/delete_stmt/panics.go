package unreach

func p1() {
	panic(1)
	g()
}

func p2() {
	(panic)(1)
	g()
}

func p3() {
	(panic(1))
	g()
}

func p4() {
	panic := func(int) {}
	panic(1)
	g()
}

func p5(panic func(int)) {
	panic(1)
	g()
}

func p6(c bool) {
M:
	for {
		if c {
			break M
		}
	}
	g()
	return
N:
	g()
	goto N
}

func p7() {
	panic(1); g()
}

func p8() { panic(1); g() }
