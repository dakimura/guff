package p
type fn[T interface{}] func(T) T
type g[T interface{}] struct{ A T }
func (g[T]) M() {}
var v = fn[int](nil)
var w = (fn[int])(nil)
var y = g[int]{}
var z = g[int].M
var q = (*g[int]).M
