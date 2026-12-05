package p

func nothing() {}
func one() int { return 1 }

type T struct{ f int }

func (T) m() {}

var gv = one

func _() {
	var b bool
	var s []int
	var m map[int]int
	var ch chan int
	var p *int
	var t T
	_, _, _, _, _, _ = b, s, m, ch, p, t

	// conditions
	if len {
	}
	if int {
	}
	if nothing() {
	}
	for len {
	}
	for int {
	}
	for nothing() {
	}

	// switch tag
	switch len {
	}
	switch int {
	}
	switch nothing() {
	}

	// send statement
	ch <- len
	ch <- int
	ch <- nothing()
	len <- 1

	// inc/dec
	len++
	int--

	// go/defer operand forms already: skip

	// index
	_ = s[len]
	_ = s[int]
	_ = s[nothing()]
	_ = m[len]
	_ = m[int]
	_ = m[nothing()]
	_ = s[len:]
	_ = s[:int]
	_ = s[:nothing()]

	// composite literal elements
	_ = []int{len}
	_ = []int{int}
	_ = []int{nothing()}
	_ = map[int]int{len: 1}
	_ = map[int]int{1: int}
	_ = map[int]int{nothing(): 1}
	_ = T{f: len}
	_ = T{int}
	_ = [...]int{nothing()}

	// unary / binary
	_ = -len
	_ = !int
	_ = -nothing()
	_ = len + 1
	_ = 1 + int
	_ = nothing() + 1
	_ = len == nil
	_ = *nothing()
	_ = <-len

	// selector on novalue
	_ = nothing().x
	// type assertion
	_ = nothing().(int)
	_ = len.(int)

	// star / paren
	_ = (len)
	_ = (nothing())

	// range
	for range len {
	}
	for range nothing() {
	}

	// assignment lhs
	len = 1
	nothing() = 1

	// key-value with typexpr key
	_ = map[int]int{int: 1}

	// conversion argument
	_ = int(len)
	_ = int(int)
	_ = int(nothing())

	// call args
	one(len)
	one(int)

	// slice of builtin / type
	_ = len[1:]
	_ = int[:]

	// return
	_ = func() int { return len }
	_ = func() int { return int }
	_ = func() int { return nothing() }

	// var decl init
	var v1 = len
	var v2 = int
	var v3 = nothing()
	_, _, _ = v1, v2, v3
	v4 := len
	v5 := int
	v6 := nothing()
	_, _, _ = v4, v5, v6
	var v7 int
	v7 = len
	v7 = int
	v7 = nothing()
	v7 += len
	v7 += int
	v7 += nothing()
	_ = v7

	// method value on T type
	_ = T.m
	_ = gv
}

func _() {
	one(nothing())
	one(new)
	_ = new(nothing())
	_ = new(len)
	_ = new(int)
	var x int
	_ = new(x)
	two(len, 1)
	two(int, nothing())
	_ = append(nil, len)
	_ = append([]int{}, int, nothing())
	type S struct{ a int }
	_ = S.a
	_ = (*S).a
	_ = len.x
	_ = nothing()[0]
	_ = len[0]
	_ = (*int)(nil)
	_ = *int
	_ = *len
	_ = []byte("x")
	_ = struct{}{}
	_ = func() {}
	_ = interface{}(nil)
	f := one
	_ = f()
	_ = &len
	_ = &int
	_ = &nothing()
	var i interface{}
	switch i.(type) {
	case nil:
	}
	switch len.(type) {
	}
	switch nothing().(type) {
	}
	select {
	case len <- 1:
	}
	var arr [len]int
	var arr2 [nothing()]int
	_, _ = arr, arr2
	const c = len
	const d = nothing()
	print(len)
	println(int)
	panic(nothing())
}

func two(int, int) {}
