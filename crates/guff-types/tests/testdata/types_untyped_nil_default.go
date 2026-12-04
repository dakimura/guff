package p


type I interface{ M() }
type T struct{}

func (T) M() {}

func h(p *int, s []int, i any, e error, f func(), m map[int]int, c chan int) {}

func k() (*int, error, any) { return nil, nil, nil }

func g() {
	var p *int
	var i any
	var e error
	var s []int
	var ii I
	_ = p == nil
	_ = nil == p
	_ = i == nil
	_ = i == 1
	_ = 1 == i
	_ = i == "s"
	_ = i != 1.5
	_ = e == nil
	_ = s == nil
	_ = ii == nil
	_ = ii == T{}
	h(nil, nil, nil, nil, nil, nil, nil)
	p = nil
	i = nil
	i = 2
	var q *int = nil
	var r any = 3
	m := map[string]any{"a": 1, "b": nil}
	_ = []any{1, nil}
	_ = []*int{nil}
	_, _, _ = q, r, m
	switch i {
	case 1, "x", nil:
	}
	switch p {
	case nil:
	}
	if p != nil && i != nil {
	}
	var ch chan int
	_ = ch == nil
	var fn func()
	_ = fn != nil
	var mp map[int]int
	_ = mp == nil
}

type F func()

func g4() {
	_ = (*int)(nil)
	_ = []int(nil)
	_ = F(nil)
	_ = any(nil)
	_ = error(nil)
	_ = map[int]int(nil)
}
