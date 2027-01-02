// Package twostep takes method values of an instance: the `$thunk` / `$bound`
// calls the instantiation wrapper, and only that one calls the method.
package twostep

type g[T any] struct{ v T }

func (g[T]) reached(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func (g[T]) unreached(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func (g[T]) bound(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func (g[T]) none(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func take() bool { return g[int].reached != nil }

func takeBound(x g[string]) bool { return x.bound != nil }

type u struct{}

func (u) x() bool { return g[int].unreached != nil }
