// Package instonly has no wrapper in its IR at all: the methods of an instance
// are reached through the method set of the boxed `g[int]` alone.
package instonly

import "fmt"

type g[T any] struct{ v T }

func (g[T]) helper(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func box() string { return fmt.Sprint(g[int]{}) }

type h[T any] struct{ v T }

func (h[T]) helper(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func keep() h[int] { return h[int]{} }
