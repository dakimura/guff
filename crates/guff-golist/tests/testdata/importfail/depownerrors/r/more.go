package r

// More than the ten errors the compiler stops at, where go/types puts them.

func id[P ~int](p P) P { return p }

func two(a, b int) int { return a }

func own() {}

type S struct{ x int }

func (S) m() {}
func (S) m() {}

func positions(c chan int, s []int, n int) int {
	var (
		_ string = s[1:]
		_ string = s[1:][0]
		_ int    = func() {}
	)
	id("x")
	id[string]("x")
	two(1)
	two()
	two(1, 2, 3)
	two(s...)
	_ = len()
	_ = len(s...)
	_ = int()
	c <- "s"
	n <- 1
	_ = n[0]
	_ = "s"[0:1:2]
	switch n {
	case 1, 2:
	case 1:
	}
	switch any(n).(type) {
	case int, nil:
	case nil, int:
	}
L:
	for {
		break
	}
}

// A call with an error in its arguments keeps its result type, unless that
// depends on the type arguments.

func count[P any](p, q P) int { return 0 }

func same[P any](p, q P) P { return p }

func noresult[P any](p, q P) {}

func vari(a ...int) int { return 0 }

func pair() (int, int) { return 0, 0 }

func results() {
	var (
		_ string = count(missing, 1)
		_ string = same(missing, 1)
		_ string = two(missing, 1)
		_ string = two(1)
		_ string = two(1, 2, 3)
		_ string = two([]int{1}...)
		_ string = vari(pair()...)
		_ string = count(1)
		_ string = count[int](1)
		_ string = same(1)
		_ string = same[int](1)
	)
	n := count(missing, 1)
	n.foo()
	_ = noresult(missing, 1)
	m := two(1)
	m.foo()
}
