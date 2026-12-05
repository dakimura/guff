package p

import "unsafe"

type T struct{ f int }

func (T) m()     {}
func (*T) pm()   {}
func g[P any](P) {}
func h[P, Q any](P) Q {
	var q Q
	return q
}

type G[P any] struct{ v P }
type F func() int

func two() (int, int) { return 1, 2 }
func take(int, int)    {}
func one(int)          {}

func _() {
	_ = T.m
	_ = (*T).pm
	_ = (T).m
	_ = []byte("x")
	_ = (*T)(nil)
	_ = (T)(T{})
	_ = F(nil)
	_ = map[int]int(nil)
	_ = interface{}(1)
	_ = struct{}{}
	_ = G[int]{}
	_ = G[int]{v: 1}
	g(1)
	g[int](1)
	_ = h[int, string]
	_ = h[int, string](1)
	var gi = g[int]
	gi(2)
	take(two())
	one(len("x"))
	_ = unsafe.Sizeof(T{})
	_ = unsafe.Offsetof(T{}.f)
	_ = new(int)
	_ = new(T)
	x := 1
	_ = new(x)
	_ = new(G[int])
	_ = len([3]int{})
	var arr [unsafe.Sizeof(x)]int
	_ = arr
	var p *int = new(int)
	*p = 1
	_ = *p
	var pp **int = &p
	_ = **pp
	var m = map[string]int{}
	m["a"]++
	_, _ = m["a"]
	var i interface{} = 1
	_, _ = i.(int)
	switch i.(type) {
	case nil, int, *T, G[int]:
	}
	var ch = make(chan int, 1)
	ch <- 1
	_, _ = <-ch
	for range 3 {
	}
	for k := range (G[[]int]{}).v {
		_ = k
	}
	print(1)
	println()
	_ = complex(1, 2)
	_ = min(1, 2)
	clear(m)
	defer println()
	go println()
	_ = append([]int{}, 1)
	_ = copy([]int{}, []int{})
	_ = cap(make([]int, 1))
	_ = func() (int, int) { return two() }
}
