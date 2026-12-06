package p

type G[T any] struct{ f func(T) T }

func (g G[T]) m() T { var z T; _ = G[T]{}; _ = id[T]; return z }
func (g *G[T]) pm()  {}

type A[T any] = []T
type IA = G[int]

func id[T any](x T) T { return x }
func apply[T any](f func(T) T, x T) T { return f(x) }
func sortFunc[S ~[]E, E any](s S, cmp func(a, b E) int) {}
func compare[T int | string](a, b T) int { return 0 }
func take(f func(int) int) {}
func ret() func(int) int { return id }

type S struct{ f func(int) int }

func _() {
	var f func(int) int = id
	f = id
	_ = f
	take(id)
	_ = apply(id, 1)
	_ = apply(id[int], 1)
	sortFunc([]int{}, compare)
	sortFunc([]string{}, compare[string])
	_ = S{f: id}
	_ = S{id}
	_ = map[string]func(int) int{"a": id}
	_ = []func(int) int{id}
	ch := make(chan func(int) int, 1)
	ch <- id
	var m map[string]func(int) int
	m["x"] = id
	_ = G[int]{}
	_ = &G[int]{}
	_ = (*G[int])(nil)
	_ = new(G[int])
	_ = G[int].m
	_ = (*G[int]).pm
	_ = IA{}
	_ = A[int]{}
	_ = A[int](nil)
	_ = len([]G[int]{})
	_ = id(id[int])
	_ = id(1)
	var x any
	switch x.(type) {
	case G[int], *G[string]:
	}
	_, _ = x.(G[int])
	type L = G[bool]
	_ = L{}
	_ = func() func(int) int { return id }
	var fs [2]func(int) int
	fs[0] = id
	fs[1] = (id[int])
	_ = fs
	_ = G[int]{f: id}
	var g G[int]
	_ = g.m()
	_ = g.f
	defer take(id)
	go take(id)
	_ = ret
	_ = struct{ f func(string) string }{id}
	_ = [...]func(int) int{0: id}
	var _ func(int) int = func() func(int) int { return id }()
	_ = []any{id[int], G[int]{}}
}

func h[T any]() {
	_ = G[T]{}
	_ = new(G[T])
	_ = (*G[T])(nil)
	var f func(T) T = id
	_ = f
	_ = id[T]
}
