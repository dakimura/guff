//go:build go1.21

// Package reads: the same loops with one variable for all iterations, as
// before go1.22.
package reads

func oldLoopVar(xs []int) {
	for i := 0; i < len(xs); i++ {
		if cond() {
			i++ // want
			return
		}
		i--
	}
	for i, x := range xs {
		use(x)
		x = 1 // want
		if cond() {
			i = 2 // want
			continue
		}
		use(i)
	}
}
