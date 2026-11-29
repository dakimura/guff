//go:build go1.22

package p

func captureQ(n int) {
	for i := 0; i < n; i++ {
		sinkF = func() int { return i }
	}
}

func rangeIntQ(n int) {
	for i := range n {
		sinkP = &i
	}
}

func rangeAddrQ(xs []int) {
	for _, x := range xs {
		sinkP = &x
	}
}

func noCondQ(n int) int {
	for i := 0; ; i++ {
		if i > n {
			return i
		}
	}
}

var gq = func() int {
	for _, x := range []int{1, 2} {
		sinkP = &x
	}
	return 0
}()
