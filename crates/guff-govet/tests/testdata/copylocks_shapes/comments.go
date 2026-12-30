package shapes

// The callee is printed with the comments that hang on its declarations and
// fields, and without the ones that only sit between statements.
func commented(s S, a []S) {
	func(v ...any) {
		// first statement

		// doc of x
		var x int // trailing
		// doc of the group
		const (
			// doc of c
			c = 1 // after c
			d = 2
		)
		type local struct {
			// doc of f
			f int // after f
			/* inline */ g int
		}
		_ = x /* dropped */ + c

		sink(v) // dropped too
	}(s)
	func(v ...any) { // no declaration
		sink(v)
	}(1, s)
	_ = struct {
		n  int        // the count
		mu mutexAlias // the lock
	}(s)
	func(o interface {
		// doc of M
		M() // after M
	}, v ...any) {
	}(nil, s)
	[]func(...any){
		func(v ...any) {
			var y int // y
			_ = y
		},
	}[0](s)
	(func(v ...any) { var z int /* z */; _ = z })(s); func(v ...any) { var w int /* w */; _ = w }(s)
	a[func() int {
		var i int // index
		return i
	}()] = s
	_ = []S{a[func() int { /* none */ return 0 }()]}
	for _, a[func() int {
		var j int // key
		return j
	}()] = range a {
	}
}
