package p

type T struct{}

func (t T) M[P any](p P) P { return p }

type G[F any] struct{ v F }

func (g G[F]) W(f F) F { return f }

func (g G[F]) X[P any](f F, p P) P { return p }

func F[X any](x X) X { return x }

func F2[A, B any](a A, b B) A { return a }

func V[X any](xs ...X) int { _ = xs; return 0 }

func R[X any]() X { var x X; return x }

func app[A any](f func(A) A, a A) A { return f(a) }

func N(int) {}

type Box[X any] func(X) X

type Pair[A, B any] struct {
	a A
	b B
}

func use() {
	_ = F(1)
	_ = F2[int](1, "x")
	_ = F2[int, string](1, "x")
	_ = F[int](1)
	var t T
	_ = t.M(2)
	_ = t.M[int](2)
	_ = T.M(t, 3)
	var g G[int]
	_ = g.W(1)
	_ = g.X(1, "s")
	_ = G[int].X(g, 1, 2.0)
	_ = V(1, 2)
	_ = V[int]()
	_ = V([]string{}...)
	var r int = R[int]()
	_ = r
	_ = app(F, 1)
	_ = (F[int])(1)
	N(1)
	var f func(int) int = F
	_ = f(1)
	func(int) {}(1)
	_ = int(1)
	fs := []func(int){N}
	fs[0](1)
	m := map[string]func(int) int{"f": F[int]}
	_ = m["f"](1)
	_ = Box[int](F[int])(1)
	_ = Pair[int, string](Pair[int, string]{})
	_ = (Box[int])(F[int])
	ps := []Pair[int, string]{}
	_ = Pair[int, string](ps[0])
}
