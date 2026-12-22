package ifaces

// A generic interface, called through its instance.
type source[T any] interface {
	next() T
}

type ints struct{}

func (ints) next() int { return 0 }
func (ints) prev() int { return 0 }

func pull(s source[int]) int { return s.next() }

func Live() int { return pull(ints{}) }

type deadSource[T any] interface {
	fetch() T
}

type strs struct{}

func (strs) fetch() string { return "" }

func deadPull(s deadSource[string]) string { return s.fetch() }

func Strs() any { return strs{} }

// A non-generic interface implemented by a generic type.
type closer interface{ shut() }

type handle[T any] struct{ v T }

func (h *handle[T]) shut() {}
func (h *handle[T]) open() {}

func closeAll(cs ...closer) {
	for _, c := range cs {
		c.shut()
	}
}

func Close() { closeAll(&handle[int]{}) }

type deadHandle[T any] struct{ v T }

func (h *deadHandle[T]) shut() {}

func deadClose() { closeAll(&deadHandle[int]{}) }

// Generic interface implemented by a generic type.
type sink[T any] interface{ put(T) }

type buf[T any] struct{ vs []T }

func (b *buf[T]) put(v T) { b.vs = append(b.vs, v) }

func drain[T any](s sink[T], v T) { s.put(v) }

func Drain() { drain[int](&buf[int]{}, 1) }
