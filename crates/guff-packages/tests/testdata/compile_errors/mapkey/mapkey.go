// Package mapkey has map types whose key cannot be compared.
package mapkey

type (
	F func()
	S struct{ f []int }
	A [2]map[int]int
	G[T any] struct{ v T }
	Later map[Del]int
	Del struct{ s S }
	Alias = []string
	Con interface{ ~int | ~[]int }
	Ok interface{ ~int | ~string }
	Cyc [10]map[Cyc]bool
	CycS []map[CycS]bool
)

var (
	a map[func(int)]bool
	b map[map[int]int]bool
	c map[[]int]bool
	d map[F]int
	e map[S]int
	f map[A]int
	g map[G[[]int]]int
	h map[G[int]]int
	i map[Alias]int
	j map[struct{ x func() }]int
	k map[[3][]int]int
	l = map[[]int]int{}
	m = make(map[F]map[S]int)
	n map[*S]int
	o map[interface{ M() }]any
	p map[undefined]int
)

type Tp[K any, C comparable, N Con, O Ok] struct {
	a map[K]int
	b map[C]int
	c map[N]int
	d map[O]int
	e map[[2]K]int
	f map[struct{ k K }]int
	g map[*K]int
	h map[G[K]]int
	i map[G[C]]int
}

func fn[K any](x map[K]int, y map[F]int) map[S]int {
	var z map[K]K
	_ = z
	type local struct{ f func() }
	_ = map[local]int{}
	_ = func(map[local]bool) {}
	switch any(x).(type) {
	case map[F]bool:
	}
	return nil
}

type I interface{ M(map[F]int) }

func (Del) m(map[Del]int) {}

type M2[K any] map[K]int
