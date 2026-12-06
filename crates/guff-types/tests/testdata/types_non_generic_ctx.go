package p

func id[T any](x T) T { return x }

type G[T any] struct{}

func take(f func(int) int) {}

func _() {
	var fn func(int) int = (id)
	fn = (id)
	take((id))
	take(id)
	_ = fn
	var g func(int) int = id
	_ = g
	_ = len(id)
	_ = len(G)
	_ = cap(G)
	_ = new(G)
	_ = make(G)
	_ = append(G)
	_ = append([]int{}, G)
	_ = min(G)
	print(G)
	println(id)
	_ = [](id)
	_ = new(id)
	_ = [...]int{G: 1}
	var m map[any]int
	_ = m[G]
	_ = m[id]
	_ = id == nil
	_ = [1]int{}[G]
	_ = (G)(nil)
	_ = ((G))(nil)
	_ = G[int]
	_ = (G[int])(struct{}{})
	type L G
	var _ G
	_ = *(*G)(nil)
	_ = func(G) {}
	go G()
	go id()
	defer id[int](1)
}
