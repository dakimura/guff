package fieldsg

type box[T any] struct {
	read  T
	dead  int
	fn    func(T) T
	inner in[T]
}

type in[T any] struct{ x, y T }

func (i in[T]) getx() T { return i.x }
func (i in[T]) gety() T { return i.y }

func Live() int {
	var b box[int]
	return b.fn(b.read) + b.inner.getx()
}

func dead() int {
	var b box[int]
	return b.inner.gety() + b.dead
}
