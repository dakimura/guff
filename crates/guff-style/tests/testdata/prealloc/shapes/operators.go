package shapes

// Operators leaf() keeps opaque (| % << and a deref/unary-plus step) still
// parenthesize and nest like binary expressions in go/printer; `- -n`.

func orRange(n, m int) {
	var s []int
	for range n | m {
		s = append(s, 1, 2)
	}
	_ = s
}

func remRange(n, m int) {
	var s []int
	for range n % m {
		s = append(s, 1, 2)
	}
	_ = s
}

func orFor(a, b int) {
	var s []int
	for i := 0; i < a|b; i += 2 {
		s = append(s, i)
	}
	_ = s
}

func orMake(a, b int, xs []int) {
	s := make([]int, a|b)
	for _, x := range xs {
		s = append(s, x)
	}
	_ = s
}

func shlSlice(n, a, b int, xs []int) {
	var s []int
	for range n {
		s = append(s, xs[:a<<b]...)
	}
	_ = s
}

func derefStep(n int, step *int) {
	var s []int
	for i := 0; i < n; i += *step {
		s = append(s, i)
	}
	_ = s
}

func unaryPlusStep(n, k int) {
	var s []int
	for i := 0; i < n; i += +k {
		s = append(s, i)
	}
	_ = s
}

func negNeg(n int) {
	var s []int
	for i := 0; i < - -n; i++ {
		s = append(s, i)
	}
	_ = s
}

func negLowerTimes(a, b, n int) {
	var s []int
	for i := -(a | b); i < n; i++ {
		s = append(s, i)
	}
	_ = s
}

func zeroMinusOr(a, b int) {
	var s []int
	for i := a | b; i < 0; i++ {
		s = append(s, i)
	}
	_ = s
}
