// Package startpos does not compile. The compiler reports an operand at its
// syntax tree's start, which for a slice expression is the `[`; `cannot index`
// is at the `[` too. The second call on a line that repeats the first one's
// message is not reported, nor counted towards the limit of ten errors.
package startpos

func two(int, int) {}

func one(int) {}

func positions(n int, ns []int) int {
	two(1); two(2)
	_ = n[0]
	_ = n[0:1]
	_ = &(n + 1)
	n = ns[1:]
	one(ns[1:])
	_ = ns[1:] + ns
	two(ns[1:][0])
	return ns[1:]
}
