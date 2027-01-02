package sa9008

import "fmt"

type H struct{ code int }

func (H) Error() string { return "" }

func simple(x any) {
	if x, ok := x.(int); ok {
		_ = x
	} else {
		fmt.Println(x)
	}
}

func twice(x any) {
	if x, ok := x.(int); ok {
	} else {
		fmt.Println(x, x)
		_ = x
	}
}

func otherOk(x any) {
	if x, good := x.(int); good {
	} else {
		_ = x
	}
}

func assigned(x any) {
	if x, ok := x.(int); ok {
	} else {
		x = 3
		fmt.Println(x)
	}
	if x, ok := x.(int); ok {
	} else {
		fmt.Println(x)
		x++
		fmt.Println(x)
	}
}

func assignedBefore(x any, b bool) {
	if x, ok := x.(int); ok {
	} else {
		if b {
			x = 1
		}
		fmt.Println(x)
	}
}

func escapes(x any) {
	if x, ok := x.(int); ok {
	} else {
		p := &x
		fmt.Println(x, p)
	}
}

func captured(x any) {
	if x, ok := x.(int); ok {
	} else {
		func() { fmt.Println(x) }()
	}
}

func capturedAlso(x any) {
	if x, ok := x.(int); ok {
		func() { x++ }()
	} else {
		fmt.Println(x)
	}
}

func elseIf(x any, b bool) {
	if x, ok := x.(int); ok {
	} else if b {
		fmt.Println(x)
	} else {
		fmt.Println(x)
	}
}

func elseIfInit(x any) {
	if x, ok := x.(int); ok {
	} else if x, ok := any(x).(string); ok {
	} else {
		fmt.Println(x)
	}
}

func chain(x any) {
	if y, ok := x.(int); ok {
		_ = y
	} else if x, ok := x.(H); ok {
	} else {
		fmt.Println(x.code)
	}
}

func loop(xs []any) {
	for _, x := range xs {
		if x, ok := x.(int); ok {
			fmt.Println(x)
		} else {
			fmt.Println(x)
		}
	}
}

func nestedLoop(xs []any, b bool) {
	for _, x := range xs {
		if b {
			if x, ok := x.(int); ok {
			} else {
				fmt.Println(x)
				continue
			}
		}
	}
}

func loopInElse(x any) {
	if x, ok := x.(int); ok {
	} else {
		for i := 0; i < 3; i++ {
			fmt.Println(x)
		}
		for i := 0; i < 3; i++ {
			fmt.Println(x)
			x++
		}
	}
}

func (h H) method(x any) {
	if x, ok := x.(H); ok {
	} else {
		fmt.Println(x.code, x)
		_ = x.Error()
	}
}

func iface(e error) {
	if e, ok := e.(interface{ Is() }); ok {
	} else {
		fmt.Println(e)
	}
}

func gen[T any](x any) {
	if x, ok := x.(T); ok {
	} else {
		fmt.Println(x)
	}
}

func parens(x any) {
	if x, ok := (x).(int); (ok) {
	} else {
		fmt.Println((x))
	}
	if x, ok := (x.(int)); ok {
	} else {
		fmt.Println(x)
	}
}

func arr(x any) {
	if x, ok := x.([3]int); ok {
	} else {
		fmt.Println(x[1], x, len(x))
		for range x {
		}
		for _, v := range x {
			_ = v
		}
	}
}

func store(x any) {
	if x, ok := x.(H); ok {
	} else {
		x.code = 1
		fmt.Println(x)
	}
	if x, ok := x.(*H); ok {
	} else {
		x.code = 1
		fmt.Println(x)
	}
}

func empty(x any) {
	if x, ok := x.(int); ok {
		_ = x
	} else {
	}
	if x, ok := x.(int); ok {
		_ = x
	}
}

func dead(x any) {
	if x, ok := x.(int); ok {
	} else {
		return
		fmt.Println(x)
	}
}

func _(x any) {
	if x, ok := x.(int); ok {
	} else {
		fmt.Println(x)
	}
}

func blank(x any) {
	if x, ok := x.(int); ok {
	} else {
		_ = x
		_, _ = x, 1
	}
}

func labeled(x any) {
	if x, ok := x.(int); ok {
	} else {
		type k struct{ x int }
		_ = k{x: x}
	}
}

var v = func(x any) {
	if x, ok := x.(int); ok {
	} else {
		fmt.Println(x)
	}
}

func multi(
	x any,
) {
	if x, ok :=
		x.(int); ok {
	} else {
		fmt.Println(x)
	}
}

func declared(x any) {
	ok := true
	_ = ok
	if x, ok := x.(int); ok {
	} else {
		fmt.Println(x)
	}
}
