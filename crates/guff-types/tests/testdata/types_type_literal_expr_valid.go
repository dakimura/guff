package p

type T struct{ f int }

func (T) m() {}

type I interface{ m() }

func g[P any](P) {}

func _(v I, t T, c chan int) {
	_ = []int{}
	_ = []int(nil)
	_ = ([]int)(nil)
	_ = map[int]int(nil)
	_ = (chan int)(nil)
	_ = (<-chan int)(c)
	_ = (func())(nil)
	_ = interface{}(1)
	_ = any(1)
	_ = struct{}{}
	_ = struct{ f int }(t)
	_ = new([]int)
	_ = new(struct{ x int })
	_ = make([]int, 1)
	_ = make(map[int]int)
	_ = make(chan int)
	_ = len([3]int{})
	_ = [...]int{1, 2}
	_ = [2][]int{}
	_ = (*[]int)(nil)
	_ = interface{ m() }.m
	interface{ m() }.m(v)
	_ = struct{ T }.m
	_ = (*struct{ T }).m
	struct{ T }.m(struct{ T }{})
	_ = v.(interface{ m() })
	_ = g[[]int]
	g[map[int]int](nil)
	switch any(v).(type) {
	case []int, map[int]int, chan int, func(), struct{}, interface{ m() }:
	}
	var _ [2]int = [2]int{}
}
