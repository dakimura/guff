package p
type T[K interface{}] struct{ k K }
func (t T[K]) M() {}
func (t *T[_]) N() {}
