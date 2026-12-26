// An integer position written with a float or complex constant. In parentheses
// the literal keeps the value it was written with, and the IR has to convert it.
// Every finding here is one about `x`: an analyzer that panics while it builds
// the IR loses them all.

package floatsizes

func makeCap(s []int, c func() int) int {
	x := 1
	x = c()
	x = c()
	v := make([]int, 0, (0.0))
	_ = v
	return x
}

func makeLen(s []int, c func() int) int {
	x := 1
	x = c()
	x = c()
	v := make([]int, (1.0), (1e2))
	_ = v
	return x
}

func makeComplex(s []int, c func() int) int {
	x := 1
	x = c()
	x = c()
	v := make([]int, 1, (2 + 0i))
	_ = v
	return x
}

func sliceKey(s []int, c func() int) int {
	x := 1
	x = c()
	x = c()
	v := []int{(1.0): 2, 3}
	_ = v
	return x
}

func arrayKey(s []int, c func() int) int {
	x := 1
	x = c()
	x = c()
	v := &[...]int{(1.0 + 1): 2, (4 + 0i): 4}
	_ = v
	return x
}

func bounds(s []int, c func() int) int {
	x := 1
	x = c()
	x = c()
	v := s[(1.0):(2.0):(3.0)]
	_ = v
	return x
}
