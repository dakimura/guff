package p

type G[T any] struct{}
type A[T any] = []T
type N struct{}
type S[T any] []T

func id[T any](x T) T { return x }

func f(x any) {}

func _() {
	_ = (*G)(nil)
	_ = G(nil)
	_ = []G(nil)
	_ = new(G)
	_ = (*A)(nil)
	_ = A(nil)
	_ = S(nil)
	_ = S{}
	_ = (*N)(nil)
	_ = G[int]{}
	_ = (*G[int])(nil)
	var fn func(int) int = id
	_ = fn
	_ = id
	var _ = new(G)
	x := G
	_ = x
	y := A
	_ = y
	var _ int = G
	f(G)
	_ = []any{G}
	_ = map[any]int{G: 1}
	_ = G == G
	_ = len(G)
	_ = (G)
	var v S[int]
	_ = v[0]
	_ = S[0]
	_ = G.m
	_ = id[int]
	_ = (id)
	_ = []any{id}
	var _ any = id
	_ = struct{ x any }{G}
	_ = func() any { return G }
	_ = func() any { return id }
	_ = *G
	_ = &G
	_ = -G
	_ = G()
	_ = A()
	_ = A[int](nil)
	switch G {
	}
	_ = interface{}(G)
	_ = any(G)
	var ch chan any
	ch <- G
	for range G {
	}
	_, _ = G, 1
	go G()
	defer G()
	if G {
	}
	G++
	_ = G.(int)
}
