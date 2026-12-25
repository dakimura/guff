// Package genericfunc has no wrapper but the instantiation wrappers of its own
// generic functions, one of them called only where nothing reaches.
package genericfunc

func reached[T any](_ T, a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func unreached[T any](_ T, a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func call() { _ = reached("s", 1); _ = reached("s", 2) }

type u struct{}

func (u) x() { _ = unreached("s", 1); _ = unreached("s", 2) }
