package p
type T[K, V interface{}] struct{ k K; v V }
var x T[int, string]
func (t *T[A, B]) M() {}
