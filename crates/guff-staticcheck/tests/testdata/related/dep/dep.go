package dep

type E struct{}

func (*E) Error() string { return "" }

var N int

type S struct{ F int; P *E }

func Fn() {}

func Gen[T any]() error { N++; return (*E)(nil) }

type G[T any] struct{}

func (G[T]) M() error { N++; return (*E)(nil) }
