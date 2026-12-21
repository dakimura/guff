package gocritic

// unnecessaryDefer is an `ast.Walk` that remembers whether the last node it
// entered was a function; only a function's own body (and a block that opens
// it) counts, a literal's body does not: its type is visited in between.

type udT struct{ f func() }

func (udT) Close() error      { return nil }
func udClose(args ...any) any { return nil }
func udFn(f func()) func()    { return f }

const udConst = 1

var udVar = 1

func udEnd() {
	println()
	defer udClose()
}

func udOnly() { defer udClose() }

func udReturn() {
	defer udClose(1, "a")
	return
}

func udReturnConst() (int, string, bool) {
	defer udClose(1 + 2)
	return udConst + 1, "x", true
}

func udReturnNil() error {
	defer udClose()
	return nil
}

func udReturnVar() int {
	defer udClose()
	return udVar
}

func udReturnParen() int {
	defer udClose()
	return (-1)
}

func udReturnNonTrivialThenEnd(b bool) int {
	return udVar
	defer udClose()
	return 1
	defer udClose("after")
	panic(1)
}

func udLastTrivialReturnWins() int {
	if udVar > 0 {
		return udVar
		defer udClose()
		return 1
	}
	return 2
}

func udReturnLeading() {
	return
	defer udClose()
}

func udNotLast() {
	defer udClose()
	println()
}

func udBlockFirst() {
	{
		defer udClose("opening block")
	}
	{
		defer udClose("second block")
	}
}

func udBlockNested() {
	{
		{
			defer udClose("nested opening block")
		}
	}
	println()
}

func udBlockEmptyFirst() {
	{
	}
	{
		defer udClose("after an empty block")
	}
}

func udBlockAfterStmt() {
	println()
	{
		defer udClose()
	}
}

func udBlocks(b bool, xs []int, v any, ch chan int) {
	if b {
		defer udClose("if")
	}
	if b {
		defer udClose("if return")
		return
	} else if !b {
		defer udClose("else if return")
		return
	} else {
		defer udClose("else return")
		return
	}
	for {
		defer udClose("for return")
		return
	}
	for range xs {
		defer udClose("range return")
		return
	}
	switch {
	case b:
		defer udClose("case return")
		return
	case !b:
		{
			defer udClose("block in case return")
			return
		}
	}
	switch v.(type) {
	case int:
		defer udClose("type case return")
		return
	default:
		if b {
			defer udClose("if in type case return")
			return
		}
	}
	select {
	case <-ch:
		defer udClose("comm return")
		return
	default:
		for {
			defer udClose("for in comm return")
			return
		}
	}
lbl:
	for {
		defer udClose("labeled return")
		return
		goto lbl
	}
}

func udLits(xs ...any) any {
	func() {
		defer udClose("called literal")
	}()
	func() {
		defer udClose("called literal return")
		return
	}()
	go func() {
		defer udClose("go literal")
	}()
	go func() {
		defer udClose("go literal return")
		return
	}()
	defer func() {
		defer udClose("deferred literal return")
		return
	}()
	f := func() int {
		defer udClose("assigned literal return")
		return 1
	}
	f()
	udClose(func() {
		defer udClose("argument literal")
	}, func() {
		defer udClose("argument literal return")
		return
	})
	var g = func() {
		defer udClose("var literal return")
		return
	}
	_ = udT{f: func() {
		defer udClose("composite literal return")
		return
	}}
	if udFn(func() {
		defer udClose("header literal return")
		return
	}) == nil {
	}
	func() {
		{
			defer udClose("opening block of a literal")
		}
	}()
	g()
	return func() {
		defer udClose("returned literal return")
		return
	}
}

func udRenderLit() {
	defer func() { udClose() }()
}

func udRenderLitTyped(p udT) {
	defer func(a int, b, c string, fs ...func() error) (n int, err error) {
		udClose()
		return 0, nil
	}(1, "a", "b", p.Close)
	return
}

func udRenderLitMultiLine() {
	defer func(
		a int, // the a
		b struct {
			// doc of x
			x int // trailing x
			y string `json:"y"`
		},
	) {
	}(1, struct {
		x int
		y string `json:"y"`
	}{})
}

func udRenderMultiLine(p *udT) {
	defer udClose(
		1,
		"two",
		func() { println() },
		func() {
			println()
		},
		func(a int) {
			println(a) // comment
			println(a + 1*2)
		},
	)
}

func udRenderSelector(ps []*udT, m map[string]udT) {
	defer m["a"+"b"].Close()
}

func udRenderParen() {
	defer (udClose)(1+2*3, [...]int{1, 2,
		3}, struct{ a, b int }{1, 2}, map[string]int{
		"a": 1,
		"b": 2,
	})
}

func udRenderStructArg() {
	defer udClose(struct {
		// doc
		a int // trailing
		b string
	}{})
}

func udRenderStructArgOne() {
	defer udClose(struct {
		a int // only trailing
	}{}, 2)
}

func udRenderMethodLit() {
	defer func() func() {
		return func() {}
	}()()
}

func udRenderParenLit() {
	defer (func() {})()
}

func udRenderSpread(xs []any) {
	defer udClose(xs...)
	/* before return */
	return // done
}

func udRenderVarLit() {
	defer udClose(func() {
		// leading
		var a int // trailing a
		_ = a
	})
}

type udGen[T any] struct{ v T }

func (g *udGen[T]) Close() {
	defer udFn2[T, int](g.v, 1)
}

func udFn2[A, B any](A, B) {}

var udPkgLit = func() {
	defer udClose()
	return
}
