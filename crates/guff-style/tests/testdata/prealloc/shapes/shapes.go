package shapes

// Shapes upstream's own testdata does not reach: capacity arithmetic over
// source expressions (unary minus, + - * /, min/max/len calls) and how
// go/printer spaces them once nested.

func negLowerVar(n, m int) {
	var x []int
	for i := -m; i < n; i++ {
		x = append(x, i)
	}
	_ = x
}

func negNegUpper(n, m int) {
	var x []int
	for i := 0; i < n - -m; i++ {
		x = append(x, i)
	}
	_ = x
}

func sumUpperMinusOne(n, m int) {
	var x []int
	for i := 1; i < n+m; i++ {
		x = append(x, i)
	}
	_ = x
}

func sumUpperCommonLeft(n, m int) {
	var x []int
	for i := n; i < n+m; i++ {
		x = append(x, i)
	}
	_ = x
}

func productUpper(n, m int) {
	var x []int
	for i := 0; i < n*m; i++ {
		x = append(x, i)
	}
	_ = x
}

func productUpperStep(n, m int) {
	var x []int
	for i := 0; i < n*m+1; i += 2 {
		x = append(x, i)
	}
	_ = x
}

func quotientUpperInclusive(n int) {
	var x []int
	for i := 1; i <= n/2; i++ {
		x = append(x, i)
	}
	_ = x
}

func minWithBinaryArgs(n, m int) {
	var x []int
	for i := 0; i < n-1 && i < m+2; i++ {
		x = append(x, i)
	}
	_ = x
}

func minSourceCallBinary(n, m int) {
	var x []int
	for i := 1; i < min(n-1, m); i++ {
		x = append(x, i)
	}
	_ = x
}

func maxSourceCallNested(n, m, k int) {
	var x []int
	for i := 0; i < max(n, m) || i < k || i < 3; i++ {
		x = append(x, i)
	}
	_ = x
}

func minAndMaxMixed(n, m, k int) {
	var x []int
	for i := 0; i < max(n, m) && i < k; i++ {
		x = append(x, i)
	}
	_ = x
}

func lenUpper(s []int) {
	var x []int
	for i := 2; i < len(s)-1; i++ {
		x = append(x, i)
	}
	_ = x
}

func lenUpperInclusiveMinusOne(s []int) {
	var x []int
	for i := 0; i <= len(s)-1; i++ {
		x = append(x, i)
	}
	_ = x
}

func lenTimesTwo(s []int, m int) {
	var x []int
	for i := m; i < len(s)*2; i++ {
		x = append(x, i)
	}
	_ = x
}

func parenUpper(n, m int) {
	var x []int
	for i := 1; i < (n + m); i++ {
		x = append(x, i)
	}
	_ = x
}

func parenTimes(n, m, k int) {
	var x []int
	for i := k; i < (n+m)*2; i++ {
		x = append(x, i)
	}
	_ = x
}

func callArgs(n, m int) {
	var x []int
	for i := 0; i < min(n*2+1, m); i++ {
		x = append(x, i)
	}
	_ = x
}

func indexUpper(s []int, j int) {
	var x []int
	for i := 0; i < s[j+1]; i++ {
		x = append(x, i)
	}
	_ = x
}

func decFromSum(n, m int) {
	var x []int
	for i := n + m; i > m; i-- {
		x = append(x, i)
	}
	_ = x
}

func rangeSliceExpr(s []int, a, b int) {
	var x []int
	for _, v := range s[a+1 : b-1] {
		x = append(x, v)
	}
	_ = x
}

func rangeIntExpr(n, m int) {
	var x []int
	for i := range n - -m {
		x = append(x, i)
	}
	_ = x
}

func multiNameAssign() {
	x, y := []int(nil), []int(nil)
	for i := range 3 {
		x = append(x, i)
		y = append(y, i)
	}
	_, _ = x, y
}

func multiNameVarValues() {
	var a, b = []int{}, []int{}
	for i := range 4 {
		a = append(a, i)
		b = append(b, i)
	}
	_, _ = a, b
}
