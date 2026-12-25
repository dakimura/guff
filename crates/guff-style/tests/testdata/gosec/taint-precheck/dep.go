// Package dep is another package to package external: its methods have no body
// there, and their wrappers call whatever they promote.
package dep

import "sync"

// Runner is promoted by an exported struct.
type Runner interface{ Run(a, b, c string) }

// Named promotes Runner's method.
type Named struct{ Runner }

// Extra is what the implementers of Runner alone do not have.
func (Named) Extra() {}

// Deeper is promoted from two levels down.
type Deeper interface{ Deep(a, b, c string) }

// Mid embeds the interface.
type Mid struct{ Deeper }

// Nested embeds the struct that does.
type Nested struct{ Mid }

// Extra is what the implementers of Deeper alone do not have.
func (*Nested) Extra() {}

// Doer mentions its type argument.
type Doer[T any] interface{ Do(a, b, c string) T }

// Generic promotes a generic interface's method.
type Generic[T any] struct{ Doer[T] }

// Extra is what the implementers of Doer alone do not have.
func (*Generic[T]) Extra() {}

// Plain embeds nothing but structs.
type Plain struct {
	sync.Mutex
	base
}

type base struct{}

func (*base) Base(a, b string) {}

// Put is a candidate of the invokes package external makes.
func (*Plain) Put(a, b string) {}

// Level is not a struct.
type Level int

// Put is a candidate of the invokes package external makes.
func (Level) Put(a, b string) {}
