package p

func F[X any](x X) X { return x }

func F2[A, B any](a A, b B) A { return a }

func H[T any](f any, t T) {}

func V[X any](xs ...X) {}

func use(xs []int) {
	_ = F[int](1, 2)
	_ = F[int]()
	_ = F[int](xs...)
	_ = F[undefinedT](1)
	_ = F[int, int](1)
	_ = F2[int](1)
	_ = F2[int](1, nil)
	H[int](F, 1)
	_ = F(1, 2)
	V[int](1, "s")
	_ = F("a" + 1)
}
