package extractparams

// guff's own shapes for unparam's receivesExtractedArgs / paramsRequiredBy:
// a function whose two or more parameters are all fed by one other call,
// fn(other()), has none of its parameters checked.

var DoWork func()

var Sink interface{}

type T int

func two() (a, b T)        { return }
func three() (a, b, c T)   { return }
func recvTwo() (r, a, b T) { return }
func one() T               { return 0 }
func pair() (T, int)       { return 0, 0 }

// go / defer forward too.
func viaGo(a, b T)    { DoWork() }
func viaDefer(a, b T) { DoWork() }

// three parameters.
func threeParams(a, b, c T) T {
	DoWork()
	return a
}

// variadic: go/ssa packs the tail into a slice, which is never an Extract.
func variadicTwo(a T, rest ...T) T {
	DoWork()
	return 0
}

func variadicThree(a T, b T, rest ...T) T {
	DoWork()
	return a
}

// method expression called directly: the receiver comes out of the call too,
// so the parameters are Extract 1 and 2 — not in order.
func (r T) methodExpr(a, b T) T {
	DoWork()
	return r
}

// generic callee.
func generic[E any](a, b E) E {
	DoWork()
	return a
}

// mixed result types.
func mixed(a T, n int) T {
	DoWork()
	return a
}

// a plain call with unrelated arguments elsewhere does not unpin.
func alsoPlain(a, b T) T {
	DoWork()
	return a
}

// called only from a closure.
func fromClosure(a, b T) T {
	DoWork()
	return a
}

// the forwarding call sits after a call that never returns.
func fatal() { panic("x") }

func afterNoReturn(a, b T) T {
	DoWork()
	return a
}

// two calls each producing one value.
func twoCalls(a, b T) T {
	DoWork()
	return a
}

// one call's results, the second assigned first.
func assigned(a, b T) T {
	DoWork()
	return a
}

func Calls(cond bool) {
	go viaGo(two())
	defer viaDefer(two())
	Sink = threeParams(three())
	Sink = variadicTwo(two())
	Sink = variadicThree(three())
	Sink = T.methodExpr(recvTwo())
	Sink = generic(two())
	Sink = mixed(pair())
	Sink = alsoPlain(1, 2)
	Sink = alsoPlain(two())
	func() {
		Sink = fromClosure(two())
	}()
	Sink = twoCalls(one(), one())
	x, y := two()
	Sink = assigned(x, y)
	if cond {
		fatal()
		Sink = afterNoReturn(two())
	}
}

// a func literal held in a local.
func Literal() {
	lit := func(a, b T) T {
		DoWork()
		return a
	}
	Sink = lit(two())
	Sink = lit(1, 2)
}

// the extracts come from a call later in the source (reached by goto): the
// position check passes, but the call has three results, not two.
func partialLater(a, b T) T {
	DoWork()
	return a
}

func Goto() {
	var a, b T
	goto L
M:
	Sink = partialLater(a, b)
	return
L:
	a, b, _ = three()
	goto M
}

// the same, extracting every result.
func wholeLater(a, b T) T {
	DoWork()
	return a
}

func Goto2() {
	var a, b T
	goto L
M:
	Sink = wholeLater(a, b)
	return
L:
	a, b = two()
	goto M
}
