package a

// One shape per arm of isDeadStore / hasStructOrArrayType, and the index
// operand's rendering (%s of an ssa.Value) for constant, parameter and
// expression indices.

type Inner struct{ v int }

type Outer struct {
	in  Inner
	p   *Inner
	n   int
	arr [2]int
}

type Emb struct {
	T1
	z int
}

type Arr [3]int

type GS[T any] struct{ v T }

type Uni struct{ ä int }

var sink any

var global *T1

func use(any) {}

// Composite literals store each element through a FieldAddr/IndexAddr.
func complit() {
	s1 := T1{x: 1} // built in a temporary and loaded: not reported
	_ = &s1
	s2 := T2{3, 4}
	s3 := [3]int{1, 2}
	s4 := [...]int{5: 1}
	_ = s2.y
	_ = s3
	_ = s4
}

func heapAlloc() {
	p := &T1{}
	p.x = 1

	q := new(T2)
	q.x = 1
	q.y = 2
	print(q.y)

	r := &T1{x: 2}
	global = r // Store whose Val is the object
}

func indices(i int, u uint, b byte, arr [4]int) {
	var a [8]int
	a[i] = 1
	a[u] = 2
	a[b] = 3
	a[i+1] = 4
	a[uint8(2)] = 5
	const k int16 = 3
	a[k] = 6
	a['\x01'] = 7
	j := 2
	a[j] = 8
	a[len(arr)] = 9
	arr[0] = 1 // value parameter, spilled
}

// The index is a φ, printed with its variable name.
func loopIndex() {
	var a [4]int
	i := 0
	for i < 4 {
		a[i] = i
		i++
	}
}

// A three-clause loop that defines its variable is built go1.22-style
// (forStmtGo122): for.loop, for.body, for.post, for.done, in that order, so
// the φ's edge from the back-edge is block 2, not the loop header's.
func loopIndexFor() {
	var a [4]int
	for i := 0; i < 4; i++ {
		a[i] = i
	}
}

// Two loop variables, the second one counting down.
func loopIndexForTwo() {
	var a [4]int
	for i, j := 0, 3; i < j; i, j = i+1, j-1 {
		a[j] = i
	}
}

// No condition and no post statement: for.post still exists (and is the
// target of continue).
func loopIndexForNoPost(n int) {
	var a [4]int
	for i := 0; ; {
		if i >= n {
			return
		}
		a[i] = 1
		i += 2
		if i == 3 {
			continue
		}
	}
}

// A captured loop variable keeps one cell per iteration: the index is a load
// through a φ over `new int (i)` cells.
func loopIndexForCaptured(fs []func() int) {
	var a [4]int
	for i := 0; i < 4; i++ {
		fs[i] = func() int { return i }
		a[i] = 2
	}
}

// Only the post statement captures it.
func loopIndexForPostCaptured(g func(func() int)) {
	var a [4]int
	for i := 0; i < 4; i, _ = i+1, 0 {
		a[i] = 3
		g(func() int { return i })
	}
}

// A labelled continue of the outer loop goes to its for.post.
func loopIndexForLabeled() {
	var a [4]int
L:
	for i := 0; i < 4; i++ {
		for j := 0; j < i; j++ {
			if j == 2 {
				continue L
			}
			a[j] = i
		}
	}
}

func loopIndexRange(s []int) {
	var a [4]int
	for i := range s {
		a[i] = 1
	}
}

func namedArray() {
	var a Arr
	a[1] = 1
	var b Arr
	b[2] = 1
	_ = b[0]
}

func nested() {
	var o Outer
	o.in.v = 1 // X is a FieldAddr: not reported
	o.n = 2
	o.arr[0] = 3 // X is a FieldAddr: not reported
	var e Emb
	e.x = 1 // promoted: X is a FieldAddr
	e.z = 2
	e.T1 = T1{}
	var o2 Outer
	o2.p = &Inner{}
	o2.p.v = 3 // through a loaded pointer
}

func arrOfStruct() {
	var a [2]T1
	a[0].x = 1 // X is an IndexAddr
	a[1] = T1{}
}

func reads() {
	var s1 T1
	s1.x = 1
	use(s1) // a call
	var s2 T1
	s2.x = 1
	sink = s2 // a load
	var s3 T2
	s3.x = 1
	p := &s3
	p.y = 2 // p is s3's Alloc: same object, other field
	var s4 T2
	s4.x = 1
	t := s4 // load
	_ = t
	var a [2]int
	a[0] = 1
	b := a // load
	_ = b
	var c [2]int
	c[0] = 1
	for range c { // range over an array local
	}
	var d [2]int
	d[0] = 1
	_ = len(d)
	var m Uni
	m.ä = 1
}

func overwrite() {
	var s T1
	s.x = 1
	s = T1{x: 2}
	var t T1
	t.x = 1
	t.x = 2
}

func closures() {
	var s T1
	f := func() { s.x = 1 } // s is a free variable
	f()

	func() {
		var t T1
		t.x = 1
	}()

	defer func() {
		var u T2
		u.y = 1
	}()

	go func() {
		var w [2]int
		w[1] = 1
	}()
}

func generic[T any, S [2]int](v T, s S) {
	var t T1
	t.x = 1
	s[0] = 2 // type parameter: Underlying is an interface
	var g GS[int]
	g.v = 1
	var h GS[T]
	h.v = v
}

func (o Outer) valueRecv() {
	o.n = 1
	o.in = Inner{}
	o.arr[1] = 2
}

func (g GS[T]) genericRecv(v T) {
	g.v = v
}

func (a Arr) arrRecv() {
	a[0] = 1
}

func cond(b bool) {
	var s T2
	if b {
		s.x = 1
	} else {
		s.y = 2
	}
	switch {
	case b:
		var t T1
		t.x = 3
	}
}

func labeled() {
	var s T1
L:
	s.x = 1
	if s.x == 0 {
		goto L
	}
}

func multiAssign() {
	var s T2
	s.x, s.y = 1, 2
	var a [2]int
	a[0], a[1] = a[1], a[0]
	var t T2
	t.x, t.y = t.y, 0
}

func opAssign() {
	var s T1
	s.x += 1
	var a [2]int
	a[1]++
}

func returnsStruct() T1 {
	var s T1
	s.x = 1
	return s
}

func namedResult() (s T1) {
	s.x = 1
	return
}

func namedResultBare() (a [2]int) {
	a[0] = 1
	return a
}

func methodValue() {
	var o Outer
	o.n = 1
	f := o.valueRecv // load + bind
	f()
}
