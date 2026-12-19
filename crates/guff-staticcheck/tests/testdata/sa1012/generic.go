package main

import "context"

// staticcheck binds the callee with TypesInfo.ObjectOf and never takes
// Origin(): a method of an instantiated generic type has the substituted
// signature, so its first parameter is context.Context, not T.

type B[T any] struct{}

func (B[T]) M(x T)          {}
func (*B[T]) P(x T)         {}
func (B[T]) Two(x T, y int) {}

func f[T any](x T) {}

type E struct{ B[context.Context] }

type A = B[context.Context]

type I[T any] interface{ M(x T) }

func use(i I[context.Context]) {
	B[context.Context]{}.M(nil) // flagged
	B[*int]{}.M(nil)            // T is *int: not flagged
	var b B[context.Context]
	b.P(nil)    // flagged
	(&b).P(nil) // flagged
	// A generic function: Uses records the generic f, whose parameter is T.
	f[context.Context](nil)
	// Method expressions: nil is not in the first-parameter slot.
	B[context.Context].M(B[context.Context]{}, nil)
	(*B[context.Context]).P(&b, nil)
	E{}.M(nil)    // promoted through an embedded field: flagged
	A{}.M(nil)    // through an alias: flagged
	i.M(nil)      // a method of an instantiated interface: flagged
	b.Two(nil, 1) // flagged
	g := b.M
	g(nil) // a variable, not a *types.Func: not flagged
}
