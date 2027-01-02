package ssaonly

// Values whose use is decided by the shape of honnef's IR (go/ir v0.8.2)
// alone: SA4006, SA4009, SA4010 and SA4017 all ask it whether a value has a
// referrer. Golden case staticcheck-sa4006-ssa-only; the expected lines are
// golangci-lint's.

type T struct {
	f int
	n *T
}

type walker interface{ next() walker }

var (
	sink    []any
	counter int
)

func use(args ...any)  { sink = args }
func num() int         { counter++; return counter }
func cond() bool       { return num() > 2 }
func fatal()           { panic(num()) }
func ptr() *T          { return &T{f: num()} }
func two() (int, bool) { return num(), cond() }

// --- a variable that escapes later is a register up to there

func splitAddress() {
	x := num() // reported
	x = num()
	use(x)
	use(&x)
}

// Nothing reads the register, so there is nothing to split.
func neverLoaded() {
	x := num()
	x = num()
	use(&x)
}

func splitClosure() {
	x := num() // reported
	x = num()
	use(x)
	use(func() { use(x) })
	x = num() // in memory from here on
}

func splitDefer(a int) {
	a = num() // reported
	a = num()
	use(a)
	defer func() { use(a) }()
}

func splitOneArm() {
	x := num() // reported
	if cond() {
		x = num()
		use(&x)
		return
	}
	x = num()
	use(x)
}

func splitInLoop() {
	x := num() // reported
	x = num()
	use(x)
	for cond() {
		use(&x)
		x = num()
	}
}

// The address is only ever held by a variable that is itself a register.
func splitByLocalPointer(a int) {
	a = num() // reported
	a = num() // reported, since nothing reads it
	p := &a
	*p = 1
	a = num() // reported, as `p` is no longer there
}

func splitByBlankStore(a int) {
	for cond() {
		if cond() {
			p := &a
			_ = p
			continue
		}
		a = num()
	}
	a = num()
}

// --- a fresh cell that nothing holds any more has no value to report

func freshCells() {
	a := &T{}
	b := &T{f: 1}
	c := new(int)
	d := &[2]int{1, 2}
	if cond() {
		a, b, c, d = ptr(), ptr(), &counter, &[2]int{2, 1}
	} else {
		a, b, c, d = nil, nil, nil, nil
	}
	use(a, b, c, d)
}

func freshCellInBlank(a *int) (res int) {
	p := a // reported
	p = new(int)
	_ = p
	res = *p // reported
	res = num()
	return
}

// --- self-assignment and useless φs

func selfAssign(a, b int) {
	a = a // reported
	b, _ = b, 1
	use(b)
}

func parenthesized(a int) {
	(a) = num() // not an identifier
	(a)++
	a++ // reported
}

func selfAssignInLoop(a int) {
	x := num() // reported
	for {
		x = x // reported
		a = a // reported
	}
}

// The φ after the `if` stands for `a` itself and stays a use of it.
func uselessPhiIsAUse(a, b int) {
	if cond() {
		a = a // reported, but `a` is not "overwritten before first use"
	}
	a = num()
	b = num() // reported, and `b` is
	b = a
	use(a, b)
}

// --- _ = x is a use

func blankStore(a int) {
	x := num()
	_ = x
	x = num() // reported
	_, x = a, num()
	_ = x
	a = 1
	use(a)
}

func blankTuple() {
	x, ok := two() // reported for ok
	_, ok = two()
	_ = ok
	use(x)
}

// --- named results stay in memory once a defer occurs, even a dead one

func deadDefer() (res int, err error) {
	res = num()
	res, err = 1, nil
	return
	defer use()
	return
}

func rangeFuncDefer(seq func(func(int) bool)) (res int) {
	res = num()
	res = 1
	for range seq {
		defer use()
	}
	return
}

func noDefer() (res int) {
	res = num() // reported
	res = 1
	return
}

// --- control flow

func everyArm(a int) {
	x := num() // reported
	if cond() {
		x = 1
	} else {
		x = 2
	}
	use(x)
	switch x = num(); x { // the tag is a use
	}
	switch a = num(); { // reported
	default:
		a = 1
	}
	use(a)
}

func backEdge() {
	x := 0
	for cond() {
		use(x)
		x = num()
	}
	x = num() // reported
}

func noReturn(a int) {
	x := num() // reported
	if cond() {
		fatal()
		use(x)
	}
	a = 1
	use(a)
}

func emptyIf() {
	x := cond() // reported
	if x {
	}
	y := num() // reported
	if cond() {
	}
	y = num()
	use(y)
}

func selectRecv(ch chan int, done chan bool) {
	var x int
	select {
	case x = <-ch: // reported
	case <-done:
	}
	x = num()
	use(x)
}

func rebound(p walker) {
	for cond() {
		p = p.next()
	}
	p = p.next() // reported
}

// --- literals built in place

func literals(m map[int]int, s []int) {
	for cond() {
		m = map[int]int{1: num()} // filling it is a use
	}
	s = []int{} // reported
	s = []int{1, 2}
	use(s)
	arr := [3]int{num()} // filled in place, nothing to report
	arr = [3]int{num(), 2, 3}
	use(arr)
}

func genericArray[A [3]int]() {
	a := A{1: num()}
	a = A{num(), 2, 3}
	use(a)
}

// Whether the φ is useless depends on the type of the zeros it merges: every
// spelled-out array type is a type of its own, a declared one is the variable's.
type (
	array  [3]int
	alias  = [3]int
	record struct{ a int }
)

func zeroArray(x [3]int) {
	if cond() {
		x = [3]int{}
	} else {
		x = [3]int{}
	}
	x = x // reported
}

func zeroNamedArray(x array) {
	if cond() {
		x = array{}
	} else {
		x = [3]int{}
	}
	x = x
}

func zeroAliasArray() {
	var x alias
	if cond() {
		x = alias{}
	}
	x = x // reported
	if cond() {
		x = alias{}
	} else {
		x = alias{}
	}
	x = x
}

func zeroStruct() {
	var x record
	for cond() {
		x = x
		x = record{}
	}
	var y struct{ a int }
	if cond() {
		y = struct{ a int }{}
	}
	y = y
}

// The dead φ of `p` must not keep the cell of the first `new` in memory.
func freshCellBehindDeadPhi() {
	var p *int
	switch {
	case cond():
		use(&p)
	default:
		if cond() {
			p = new(int)
		}
		if cond() {
			p = &counter
			use(p)
		}
		panic(1)
	}
}

// --- SA4010

func appends(p []int) (out []int) {
	x := []int{}
	x = append(x, 1) // reported
	var y []int
	y = append(y, 1)
	_ = y
	z := []int{}
	for cond() {
		z = append(z, num()) // reported
	}
	p = append(p, 1) // reported
	w := []int{1}
	w = append(w, 2)
	out = append(out, w...)
	return out
}

func appendsIntoOld(old []int) {
	old = []int{}
	old = append(old, 1) // reported
	var fresh []int
	fresh = []int{}
	fresh = append(fresh, 1) // reported
}

// --- SA4017

func pure(a int) int { return a + 1 }

func pureCalls() {
	x := pure(1) // reported
	x = pure(2)
	_ = x
	pure(3)      // reported
	y := pure(4) // reported
	y = pure(5)
	use(y, &y)
}

// --- `_ = &x` stores the address, so `x` stays in memory from there on

func blankAddr() {
	x := num()
	_ = &x
}

func blankAddrVar() {
	x := num()
	var _ = &x
	y := num()
	var _ *int = (&y)
}

func blankAddrTuple() {
	_, err := two()
	_ = &err
	a, b := num(), num()
	_, _ = &a, &b
}

func blankAddrAfterRead() {
	x := num()
	use(x)
	x = num()
	_ = &x
}

func blankAddrOverwritten() {
	x := num() // not reported: nothing loads `x`, so it is never lifted
	x = num()
	_ = &x
}

func blankAddrSplit() {
	x := num() // reported
	x = num()
	use(x)
	_ = &x
	x = num() // in memory by now
}

func blankAddrBranch() {
	x := num() // reported
	x = num()
	use(x)
	if cond() {
		_ = &x
		x = num()
	} else {
		x = num()
	}
}

func blankAddrLoop() {
	x := num()
	for cond() {
		use(x)
		x = num()
		_ = &x
	}
	x = num()
}

func blankAddrParam(a int) {
	a = num()
	_ = &a
}

func blankAddrParamRead(a int) {
	a = num()
	use(a)
	_ = &a
}

func blankAddrResult() (r int) {
	r = num()
	_ = &r
	r = num()
	return 1
}

func blankAddrOther() {
	x := num()
	_ = &x
	y := num() // reported
	y = num()
	use(y)
	y = num() // reported
}

func blankAddrField() {
	t := T{f: 1}
	_ = &t.f
	t = T{f: 2}
	p := ptr()
	_ = &p.f
	p = ptr() // reported
}

func blankAddrClosure() {
	x := num()
	func() {
		y := num()
		_ = &y
		_ = &x
		y = num()
	}()
	x = num()
}

func blankAddrGeneric[E any](e E) {
	x := e
	_ = &x
	x = e
	e = x // reported
}

func blankAddrRange(xs []int) {
	for i, v := range xs {
		_ = &i
		v = num()
		_ = &v
	}
}

func blankAddrUnreachable() {
	x := num() // reported
	return
	_ = &x
}

func blankAddrAppend() {
	x := []int{}
	x = append(x, 1)
	_ = &x
	y := []int{}
	y = append(y, 1)
	use(len(y))
	y = append(y, 2)
	_ = &y
}

func blankAddrPure() {
	x := pure(1)
	_ = &x
	x = pure(2)
	_ = &x
	y := pure(3) // reported
	y = pure(4)
	use(y)
	_ = &y
}

// What is read from `x` is not the value stored to it: `a` is used, the copy
// in `y` is not.
func blankAddrCopy(a int) {
	x := a
	_ = &x
	y := x // reported
	y = num()
	use(a, x, y)
	b := []int{}
	b = append(b, 1)
	_ = &b
	use(b)
}
