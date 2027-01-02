package clausevar

// In go/ir the variable of a type switch is a result of the switch, not the
// value switched on. Only comparisons of that result are quiet: what a clause
// boxes or assigns itself is reported.

type E struct{}

func (*E) Error() string { return "" }

type I interface{ Error() string }

var calls int

func get() error { calls++; return (*E)(nil) }

func two() (int, error) { calls++; return 1, (*E)(nil) }

func unknown() any { calls++; return nil }

func concrete(x any) {
	switch y := x.(type) {
	case *E:
		var i I = y
		if i == nil {
		}
		var a any = y
		_ = a == nil
		b := any(y)
		_ = b != nil
		_ = any(y) == nil
		c := a
		_ = c == nil
	case int:
		x = y
		_ = x == nil
	}
}

func boxed() {
	var x any = &E{}
	_ = x == nil
	switch y := x.(type) {
	case *E:
		_ = x == nil
		x = y
		_ = x == nil
	case error, int:
		_ = x == nil
		_ = y == nil
		z := y
		_ = z == nil
		_ = (y) == nil
	case interface{ Foo() }:
		_ = y == nil
	case nil:
		_ = y == nil
	default:
		_ = y == nil
	}
}

func reassigned(b bool) {
	switch y := get().(type) {
	case *E:
		y = &E{}
		var e error = y
		_ = e == nil
	case I:
		y = &E{}
		_ = y == nil
	case interface{ A() }, interface{ B() }:
		_ = y == nil
		y = &E{}
		_ = y == nil
		y = get()
		_ = y == nil
		if b {
			y = &E{}
		}
		_ = y == nil
	case nil:
		y = &E{}
		_ = y == nil
	default:
		_ = y == nil
		_, y = two()
		_ = y == nil
	}
}

func copies(b bool) {
	switch y := get().(type) {
	case interface{ A() }, interface{ B() }:
		e := y
		_ = e == nil
		e = &E{}
		_ = e == nil
		e = y
		_ = e == nil
		f := e
		_ = f == nil
		_, g := two()
		_ = g == nil
		g = y
		_ = g == nil
		if b {
			g = e
		}
		_ = g == nil
		var h, i = y, error(&E{})
		_, _ = h == nil, i == nil
		h, i = i, h
		_, _ = h == nil, i == nil
	}
}

// The value switched on is in a variable, which keeps it.
func variable() {
	_, err := two()
	switch y := err.(type) {
	case interface{ A() }, interface{ B() }:
		_ = err == nil
		_ = y == nil
		e := err
		_ = e == nil
		func() {
			_ = err == nil
			_ = y == nil
		}()
	default:
		e := y
		_ = e == nil
		_ = err == nil
	}
}

func nested() {
	e := get()
	switch x := e.(type) {
	case interface{ A() }, interface{ B() }:
		switch y := x.(type) {
		case *E:
			var i I = y
			_ = i == nil
		default:
			_ = y == nil
			_ = x == nil
			_ = e == nil
		}
	case *E:
		switch y := any(x).(type) {
		case int, string:
			_ = y == nil
			_ = any(x) == nil
		case *E:
			_ = any(y) == nil
		}
	}
}

func operands(p *E, m map[int]error) {
	switch y := any(p).(type) {
	case int, string:
		_ = y == nil
	}
	switch y := (error(p)).(type) {
	case interface{ A() }, interface{ B() }:
		_ = y == nil
	}
	switch y := any(3).(type) {
	case int:
		_ = any(y) == nil
	default:
		_ = y == nil
	}
	switch y := (func() any { return p })().(type) {
	default:
		_ = y == nil
	}
	switch y := m[0].(type) {
	case nil:
		var z error = &E{}
		_ = z == nil
		_ = y == nil
	case *E:
		z := error(y)
		_ = z == nil
	}
	switch get := get; y := get().(type) {
	default:
		_ = y == nil
	}
	switch y := unknown().(type) {
	case *E, error:
		var z any = 1
		_ = z == nil
		z = y
		_ = z == nil
	}
}

func generic[T any, P interface{ *E }](t T, p P) {
	switch y := any(t).(type) {
	case int:
		_ = any(y) == nil
	default:
		_ = y == nil
	}
	switch y := any(p).(type) {
	case T:
		_ = any(y) == nil
	case *E:
		_ = any(y) == nil
	case int, string:
		_ = y == nil
	}
}

// The address of the variable is taken.
func escapes(use func(any)) {
	switch y := get().(type) {
	case interface{ A() }, interface{ B() }:
		_ = y == nil
		use(&y)
		_ = y == nil
		y = &E{}
		_ = y == nil
	default:
		_ = y == nil
		defer func() { y = nil }()
		_ = y == nil
	}
}

func loops(n int) {
	for i := 0; i < n; i++ {
		switch y := get().(type) {
		case interface{ A() }, interface{ B() }:
			e := y
			for e == nil {
				e = y
			}
			for e != nil {
				e = &E{}
			}
		}
	}
}

// Which assignment reaches the comparison decides.
func order(b bool, errs []error) {
	e := get()
	switch y := e.(type) {
	case interface{ A() }, interface{ B() }:
		_ = y == nil
		if b {
			y = e
			_ = y == nil
		}
		_ = y == nil
		y = e
		_ = y == nil
		z := e
		_ = z == nil
		for range 3 {
			_ = z == nil
		}
		z = y
		_ = z == nil
		for range 3 {
			w := y
			_ = w == nil
			w = e
			_ = w == nil
			switch v := w.(type) {
			case nil, *E:
				_ = v == nil
				v = e
				_ = v == nil
			}
		}
		for _, y = range errs {
			_ = y == nil
		}
	case nil:
		y = y
		_ = y == nil
		_ = error(y) == nil
		_ = any(y) == nil
	}
	e = e
	_ = error(e) == nil
	_ = e == nil
}
