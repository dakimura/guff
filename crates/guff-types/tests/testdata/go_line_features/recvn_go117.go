package p
type T[P, Q interface{}] struct{}
func (T[_]) m() {}
