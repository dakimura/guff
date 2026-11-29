//go:build go1.18

package p

func captureR(n int) {
	for i := 0; i < n; i++ {
		sinkF = func() int { return i }
	}
}

func rangeAddrR(xs []int) {
	for _, x := range xs {
		sinkP = &x
	}
}
