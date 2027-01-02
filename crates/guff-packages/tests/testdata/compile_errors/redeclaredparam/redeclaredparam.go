// Package redeclaredparam declares a receiver, parameter or result twice: each
// is `x redeclared in this block`, and a bare return past one is reported too.
package redeclaredparam

func params(a int, a string) {}

func result(b int) (b int) { return }

type box[P any] struct{}

func (t box[P]) receiver(P int, t int) {}

func typeParam[T any](T int, _, _ int) {}

var literal = func(c, c int) {}

type inner interface{ method(d int) (d string) }

func noBody(e, e int)
