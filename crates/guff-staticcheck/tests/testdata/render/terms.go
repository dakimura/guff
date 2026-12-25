package e

type B interface{ ~bool }
type In interface{ ~int | ~uint8 }
type Mix interface{ ~int | ~float64 }
type C1 interface{ ~chan int }
type MyB bool

func s1002[T B](a T, m MyB, x, y int, b bool) int {
	if a == true {
		return 1
	}
	if m == false {
		return 2
	}
	if x == y == true {
		return 3
	}
	if true == (b != false) {
		return 4
	}
	return 0
}

func or0[T In, M Mix](a T, x int8) (T, int) {
	_ = a & 0
	_ = a | 0
	_ = x ^ 0
	_ = 'a' | 0
	return a ^ 0, 3 & 0
}

func mk[A C1](n int) {
	_ = make(A, 0)
	_ = make([]int, n, n)
	_ = make([]int, len(struct{ s string }{}.s), len(struct{ s string }{}.s))
	_ = make([]func(), n, n)
	_ = make([]int, func() int { return 1 }(), func() int { return 1 }())
}

func same[A In, M Mix](a A, m M, x, y int) {
	_ = a == a
	_ = m == m
	_ = x &^ x
	_ = a &^ a
	_ = x &^ y
}

func neg(p *bool, a, b bool) {
	_ = !!*p
	_ = !!(a && b)
	_ = !(!(a))
	_ = !!!a
	_ = !(!(a || b))
}

func g() bool { return true }

func chain(a, b bool, n int) int {
	if a {
		return 1
	} else if b {
		return 2
	} else if g() {
		return 3
	} else if a {
		return 4
	} else if b {
		return 5
	} else if a {
		return 6
	}
	if n > 1 {
	} else if x := n; x > 2 {
		return 1
	} else if n > 3 {
		return 2
	} else if n > 3 {
		return 3
	}
	if g() {
		return 1
	} else if a {
		return 2
	} else if a {
		return 3
	}
	if a {
		return 1
	} else if b {
		return 2
	} else if a {
		return 3
	} else if a {
		return 4
	}
	return 0
}

var _ = []any{s1002[MyB], or0[int, int], mk[chan int], same[int, int], neg, chain}
