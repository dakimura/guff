package shapes

// Shapes for the rest of gordonklaus/ineffassign's walk: the operations that
// may panic (and so, under a defer, read the named results), which operands
// escape, and the bodies it reaches.

func ints() []int { return nil }

type pt struct{ x int }

// flagged: an index read does not escape the slice.
func indexRead(c bool) int {
	a := ints()
	if c {
		return 0
	}
	a = ints()
	return a[0]
}

// not flagged: `&a[0]` escapes a.
func indexAddr(c bool) *int {
	a := ints()
	p := &a[0]
	a = ints()
	a = ints()
	_ = a
	return p
}

// not flagged: `&(a[0])` is a ParenExpr, so it does not escape a; the first
// store is read by the index.
func parenIndexAddr() *int {
	a := ints()
	p := &(a[0])
	a = ints()
	_ = a
	return p
}

// flagged: a function literal in a package-level var initializer is a body
// like any other.
var pkgFunc = func() {
	x := 1
	x = 2
	_ = x
}

// flagged: and one nested in a composite literal of an initializer.
var pkgFuncs = []func(){
	func() {
		y := 1
		y = 2
		_ = y
	},
}

func send(ch chan int) (err error) {
	defer func() { recover() }()
	err = nil // not flagged: the send may panic
	ch <- 1
	err = nil
	return
}

func divide(a, b int) (n int, err error) {
	defer func() { recover() }()
	n = 1 // not flagged: a / b may panic
	_ = a / b
	n = 2 // not flagged: a % b may panic
	_ = a % b
	n = 3 // not flagged: a /= b may panic
	a /= b
	n = 4 // not flagged: a %= b may panic
	a %= b
	n = 5 // not flagged: == may panic on interfaces
	_ = any(a) == any(b)
	n = 6 // flagged: < does not panic
	_ = a < b
	n = 7
	return
}

func derefs(p *pt, v any, s []int) (n int) {
	defer func() { recover() }()
	n = 1 // not flagged: *p may panic
	_ = *p
	n = 2 // not flagged: p.x may panic
	_ = p.x
	n = 3 // not flagged: v.(int) may panic
	_ = v.(int)
	n = 4 // not flagged: s[1:] may panic
	_ = s[1:]
	n = 5 // not flagged: s[0] may panic
	_ = s[0]
	n = 6
	return
}
