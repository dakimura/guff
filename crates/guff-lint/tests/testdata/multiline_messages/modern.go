// Package modern holds modernize fixes whose operands span lines or hold
// comments.
package modern

import (
	"strings"

	"example.com/golden/dep"
)

type pair struct{ src, dst map[string]int }

func copies(p pair, f func(int, int) map[string]int) {
	for k, v := range p.
		src {
		p.dst[k] = v
	}
	for k, v := range f(1,
		2) {
		p.dst[k] = v
	}
	for k, v := range p.src { // c1
		// c2
		p.dst[k] = v // c3
	}
}

func bounds(a, b int, f func(int, int) int) int {
	x := f(a,
		b)
	if x < b {
		x = b
	}
	y := a // y
	if y > b+
		1 {
		// smaller
		y = b +
			1
	}
	return x + y
}

func seqs(s string, f func(int, int) string) {
	for _, p := range strings.Split(s,
		",") {
		_ = p
	}
	for _, p := range strings.Split(f(1,
		2), ",") {
		_ = p
	}
	for _, p := range strings. // c
					Fields(s) {
		_ = p
	}
}

func contains(xs []string, f func(int, int) string) bool {
	for _, x := range xs {
		if x == f(1,
			2) {
			return true
		}
	}
	return false
}

var inlined = dep.
	Old + dep.Old
