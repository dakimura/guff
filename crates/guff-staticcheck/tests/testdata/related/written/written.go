package written

import "os"

type E struct{}

func (*E) Error() string { return "" }

var calls, other int

var table = map[string]*E{}

func get() error { calls++; return (*E)(nil) }

func two() (int, error) { calls++; return 1, (*E)(nil) }

// The address of a variable of the package leads to its declaration, that of
// another package's variable nowhere.
func globals() {
	var z any = &other
	_ = z == nil
	p := &calls
	z = p
	_ = z == nil
	z = &os.Args
	_ = z == nil
	z = os.Args
	_ = z == nil
	z = table
	_ = z == nil
	z = &elsewhere
	_ = z == nil
}

// The source of an untyped nil is the statement that assigns it.
func nils() (res *E) {
	var z any
	z = res
	_ = z == nil
	var u *E = nil
	z = u
	_ = z == nil
	u = nil
	z = u
	_ = z == nil
	var f *E
	var m map[int]int
	f, m = nil, nil
	z = f
	_ = z == nil
	z = m
	_ = z == nil
	var a, b *E = nil, (nil)
	z = b
	_ = z == nil
	z = a
	_ = z == nil
	return
}

func literal() {
	_ = func() (r *E) {
		var z any = r
		_ = z == nil
		return
	}
}

// go/ir has an instruction of its own for a type switch: `case nil` compares
// nothing, and what the clauses declare is not the result of the call.
func switches(b bool) {
	switch err := get().(type) {
	case nil:
	case *E, interface{ Foo() }:
		_ = err == nil
		e2 := err
		_ = e2 == nil
		_ = get() == nil
	default:
		_ = err == nil
	}
	switch any(3).(type) {
	case nil:
	}
	switch _, err := two(); y := err.(type) {
	case nil, *E:
		_ = y == nil
		_ = err == nil
	}
	switch y := any(b).(type) {
	case nil:
		_ = y == nil
	case bool:
		p := &y
		if p == nil {
		}
	case int, string:
		p := &y
		if p == nil {
		}
	default:
		p := &y
		if p == nil {
		}
	}
	switch get() {
	case nil:
	}
}

// The body of the loop is a function that ir.EnclosingFunction does not know.
func iterators(seq func(func() bool), seq1 func(func(int) bool), x any) {
	for range seq {
		c := make(chan int)
		if c == nil {
		}
		if x, ok := x.(int); ok {
		} else {
			println(x)
		}
		func() {
			c := make(chan int)
			if c == nil {
			}
			if x, ok := x.(int); ok {
			} else {
				println(x)
			}
		}()
		_ = get() == nil
	}
	for i := range seq1 {
		var z any = i
		_ = z == nil
		z = &i
		_ = z == nil
	}
	func() {
		c := make(chan int)
		if c == nil {
		}
	}()
}

func shadowed() {
	c := make(chan int)
	if c == nil {
	}
	if (c) == (nil) {
	}
	nil := c
	if c == nil {
	}
}
