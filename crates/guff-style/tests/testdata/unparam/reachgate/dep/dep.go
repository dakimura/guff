// Package dep is what the other packages of this case import: a generic type
// that can hold a type of theirs, and plain ones that cannot.
package dep

type Box[T any] struct{ V T }

func (b Box[T]) Get() T { return b.V }

type Phantom[T any] struct{}

func (Phantom[T]) Name() string { return "phantom" }

type Plain struct {
	Next *Plain
	In   Box[int]
}

func (Plain) Self() *Plain { return nil }

func (Plain) Hook(f func()) { f() }
