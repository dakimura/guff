// Package uncheckedbody has functions that the type checker never gets to, or
// that it evaluates twice.
package uncheckedbody

type T struct{}

// The extra value is not checked, but the compiler's parser read it.
var a = 1, func(x int) { break }
var b = 1, func() {}

const (
	A, B = 1, T{}
	C
)

func take(any) {}

var c = func() int {
	take(map[[]int]int{}[nil])
	take([]func(){func() {
		goto L
		y := 1
		_ = y
	L:
		goto M
	}}[0])
	return 0
}()
