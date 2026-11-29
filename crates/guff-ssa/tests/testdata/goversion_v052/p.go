package p

var (
	sinkF func() int
	sinkS func() string
	sinkP *int
	sinkA any
)

func capture(n int) {
	for i := 0; i < n; i++ {
		sinkF = func() int { return i }
	}
}

func simple(n int) int {
	s := 0
	for i := 0; i < n; i++ {
		s += i
	}
	return s
}

func twoVars(n int) int {
	s := 0
	for i, j := 0, n; i < j; i, j = i+1, j-1 {
		s += i * j
	}
	return s
}

func twoVarsCapture(n int) {
	for i, j := 0, n; i < j; i, j = i+1, j-1 {
		sinkF = func() int { return i - j }
	}
}

func addrOf(n int) {
	for i := 0; i < n; i++ {
		sinkP = &i
	}
}

func noCond(n int) int {
	for i := 0; ; i++ {
		if i > n {
			return i
		}
	}
}

func noCondCapture(n int) {
	for i := 0; ; i++ {
		if i > n {
			break
		}
		sinkP = &i
	}
}

func noCondNoPost(n int) int {
	s := 0
	for i := 0; ; {
		s += i
		if s > n {
			break
		}
		i++
	}
	return s
}

func forever(n int) int {
	i := 0
	for {
		i++
		if i > n {
			break
		}
	}
	return i
}

func postOnly(n int) int {
	i := 0
	for ; ; i++ {
		if i > n {
			break
		}
	}
	return i
}

func assignInit(n int) int {
	var i int
	s := 0
	for i = 0; i < n; i++ {
		s += i
	}
	return s + i
}

func labelled(n int) int {
	s := 0
outer:
	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			if j == i {
				continue outer
			}
			if j > 5 {
				break outer
			}
			sinkP = &j
			s += j
		}
	}
	return s
}

func continueCapture(n int) {
	for i := 0; i < n; i++ {
		if i%2 == 0 {
			continue
		}
		sinkF = func() int { return i }
	}
}

func rangeSlice(xs []int) int {
	s := 0
	for i, x := range xs {
		s += i * x
	}
	return s
}

func rangeCapture(xs []int) {
	for i, x := range xs {
		sinkF = func() int { return i + x }
	}
}

func rangeAddr(xs []int) {
	for _, x := range xs {
		sinkP = &x
	}
}

func rangeArray(a [3]int) {
	for i := range a {
		sinkP = &i
	}
}

func rangeMap(m map[string]int) {
	for k, v := range m {
		if v > 0 {
			sinkS = func() string { return k }
		}
	}
}

func rangeString(s string) int {
	n := 0
	for i, r := range s {
		sinkP = &i
		n += int(r)
	}
	return n
}

func rangeChan(c chan int) {
	for v := range c {
		sinkP = &v
	}
}

func rangeKeyOnly(xs []int) {
	for i := range xs {
		sinkP = &i
	}
}

func rangeBreak(xs []int) int {
	for i, x := range xs {
		if x > 3 {
			sinkP = &i
			break
		}
		if x < 0 {
			continue
		}
	}
	return 0
}

func rangeAssign(xs []int) int {
	var i, x int
	for i, x = range xs {
	}
	return i + x
}

func nested(n int) func() {
	return func() {
		for i := 0; i < n; i++ {
			sinkF = func() int { return i }
		}
	}
}

func generic[T any](xs []T) {
	for i := 0; i < len(xs); i++ {
		sinkP = &i
	}
	for _, x := range xs {
		sinkA = &x
	}
}

var g = func() int {
	for i := 0; i < 3; i++ {
		sinkF = func() int { return i }
	}
	return 0
}()
