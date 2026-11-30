package p

type T struct{}

func (t T) M[P any](p P) P { return p }

func (T) N(int) {}

type G[F any] struct{ v F }

func (g G[F]) W[P any](p P) (F, P) { return g.v, p }

type E struct{ T }

func Gen[X any](x X) X { return x }

func use() {
	var t T
	_ = t.M[int]
	_ = t.M(2)
	_ = T.M[int]
	var f func(T, int) int = T.M
	_ = f
	_ = G[int]{}.W[*string]
	_ = G[int].W[bool]
	var e E
	_ = e.M[uint]
	_ = E.M[int8]
	_ = (*T).M[int16]
	_ = t.N
	_ = T.N
	_ = Gen[int]
	_ = Gen(3)
}

func (t T) U[P any](P) {}

func (t T) Z[P any]() {}

func use2() {
	var t T
	_ = T.U[int]
	_ = T.Z[int]
	_ = t.U[int]
}

func app[A any](f func(A) A, a A) A { return f(a) }

func app2[A any](f func(T, A) A) {}

func take(f func(int) int) {}

func use3() {
	var t T
	_ = app(Gen, 1)
	_ = app(t.M, 1)
	app2[int](T.M)
	take(t.M)
	take(Gen)
}

func Gen2[A, B any](a A, b B) {}

func (t T) Pair[A, B any](a A, b B) {}

func (t *T) PM[P any](p P) {}

func (t T) V[P any](p ...P) {}

func take2(func(int, string)) {}

type Box[X any] struct{ x X }

func (b Box[X]) Id[P any](p P) X { return b.x }

type EB struct{ Box[int] }

func take3(func(string) int, func(string) bool) {}

func use4() {
	var t T
	take2(Gen2[int])
	Gen2[int](1, "x")
	take2(t.Pair[int])
	t.Pair[int](1, "x")
	g := &G[int]{}
	_ = g
	_ = t.PM[int]
	_ = T.V[int]
	_ = (*T).V[int]
	var eb EB
	_ = eb.Id[string]
	_ = EB.Id[string]
	var a Box[int]
	var b Box[bool]
	take3(a.Id, b.Id)
}
