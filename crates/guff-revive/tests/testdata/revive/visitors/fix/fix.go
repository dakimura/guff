// Package fix holds the shapes for which revive offers a rewritten line.
package fix

import (
	"errors"
	"fmt"
	"testing"
)

type box struct{ i int }

func wrapped(n int) error {
	if n == 1 {
		return errors.New(fmt.Sprintf("x %d", n)) // kept
	}
	return errors.New(
		fmt.Sprintf("x %d", n),
	)
}

func helper(t *testing.T, tt struct{ T *testing.T }) {
	t.Error(fmt.Sprintf("x %d", 1))
	tt.T.Error(fmt.Sprintf("x %d", 1))
}

func ranges(s []int, m map[string][]int, b *box, ch []chan int) {
	for i, _ := range s {
		_ = i
	}
	for _, _ = range s {
	}
	for b.i, _ = range s {
		for k, _ := range m { // the comment goes
			_ = k
		}
	}
	for s[0], _ = range m["a"] {
	}
	for (b.i), _ = range (s) {
	}
	for i, _ := range append(s,1,2) {
		_ = i
	}
	for i, _ := range []int{1,2,
		3} {
		_ = i
	}
	for i, _ := range [...]func(){func() {}, nil} {
		_ = i
	}
}
