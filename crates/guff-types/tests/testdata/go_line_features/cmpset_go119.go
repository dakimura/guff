package p
type Set[T comparable] map[T]struct{}
var S Set[interface{}]
var O Set[int]
type st struct{ e error }
var P Set[st]
func g[T comparable](t T) {}
func h(e error) { g(e); g(1); g[error](e) }
func k[U comparable](u U) { g(u); g[interface{ comparable }](nil) }
