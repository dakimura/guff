// Package partialarrays assigns array literals with fewer elements than the
// array has. honnef's go/ir fills them in place; go/ssa, which unparam reads,
// builds them in a temporary, so the variable is lifted to a register and the
// assignment is no use of a parameter.
package partialarrays

import "os"

var (
	sink  any
	count int
)

func use(a ...any) { sink = a }

func work() { count++ }

func num() int { count++; return count }

type arr [3]int

type holder struct{ v [3]int }

// The parameter is overwritten before it is read: unused.

func partial(a [3]int) {
	work()
	a = [3]int{num()}
	use(a)
}

func keyed(a [3]int) {
	work()
	a = [3]int{1: num()}
	use(a)
}

func constants(a [3]int) {
	work()
	a = [3]int{1}
	use(a)
}

func namedType(a arr) {
	work()
	a = arr{num()}
	use(a)
}

func namedFromUnnamed(a arr) {
	work()
	a = [3]int{num()}
	use(a)
}

func nested(a [2][3]int) {
	work()
	a = [2][3]int{{num()}}
	use(a)
}

func empty(a arr) {
	work()
	a = [3]int{}
	use(a)
}

func boxed(a [2]any) {
	work()
	a = [2]any{num()}
	use(a)
}

func (h holder) method(a [3]int) {
	work()
	a = [3]int{h.v[0]}
	use(a)
}

func parallel(a [3]int, b [3]int) {
	work()
	a, b = [3]int{num()}, [3]int{2: num()}
	use(a, b)
}

func bothBranches(a [3]int) {
	if num() > 1 {
		a = [3]int{num()}
	} else {
		a = [3]int{1: num()}
	}
	use(a)
}

func recursive(a [3]int, n int) {
	if n > 0 {
		recursive(a, n-1)
	}
	a = [3]int{num()}
	use(a)
}

func neverRead(a [3]int) {
	work()
	a = [3]int{num()}
}

func full(a [3]int) {
	work()
	a = [3]int{num(), 2, 3}
	use(a)
}

func blankAddr(a [3]int) {
	work()
	a = [3]int{num()}
	_ = &a
}

// A store of the literal into a global pins its signature: not reported.

var packageLit = func(a [3]int) {
	work()
	a = [3]int{num()}
	use(a)
}

func localLit() {
	f := func(a [3]int) {
		work()
		a = [3]int{num()}
		use(a)
	}
	f([3]int{num()})
}

// Its address goes to a variable nothing reads: unused as well.

func deadPointer(a int) {
	var q *int
	use(q)
	q = &a
}

func blankPointer(a int) {
	var q *int
	q = &a
	_ = q
	work()
}

func deadPhi(a int) {
	var q *int
	if num() > 1 {
		q = &a
	}
	_ = q
	work()
}

func afterExit(a int) {
	q := &a
	work()
	os.Exit(1)
	use(q)
}

// Used.

func livePointer(a int) {
	var q *int
	if num() > 1 {
		q = &a
	}
	use(q)
}

func oneBranch(a [3]int) {
	if num() > 1 {
		a = [3]int{num()}
	}
	use(a)
}

func ownElement(a [3]int) {
	work()
	a = [3]int{a[2], num()}
	use(a)
}

func elementAfter(a [3]int) {
	work()
	a = [3]int{num()}
	a[1] = 2
	use(a)
}

func capturedVar(a [3]int) {
	work()
	a = [3]int{num()}
	use(func() { use(a) })
}

func readBefore(a [3]int) {
	use(a)
	a = [3]int{num()}
	use(a)
}

// A stub: only constants on the way to the return.

func stub(a [3]int) [3]int {
	a = [3]int{1}
	return a
}

// What the callers and the returns look like depends on the body as well.

func resultOfZero(n int) arr {
	use(n)
	var x arr = [3]int{}
	return x
}

func helper(n int, a arr) int {
	use(n, a)
	return num()
}

func callers() {
	var x [3]int
	x = [3]int{num()}
	use(x)
	var z arr = [3]int{}
	helper(7, z)
	helper(7, z)
	helper(7, z)
	helper(7, z)
}

// The result only reaches a variable nothing reads afterwards.

func onlyDeadPhi(n int) int {
	use(n)
	return num()
}

func deadPhiCallers() {
	x := 0
	use(x)
	if num() > 1 {
		x = onlyDeadPhi(num())
	}
	_ = x
	y := 0
	use(y)
	for num() > 1 {
		y = onlyDeadPhi(num())
	}
	_ = y
}

// A function, or a variable holding one, that only a dead phi mentions.

func deadPhiFuncA(a int) { work() }

func deadPhiFuncB(a int) { work() }

func livePhiFuncA(a int) { work() }

func livePhiFuncB(a int) { work() }

func (h holder) deadThunk(a int) { count += a }

func (h holder) deadThunkAlt(a int) { count += a }

func funcPhis() {
	f := deadPhiFuncA
	if num() > 1 {
		f = deadPhiFuncB
	}
	_ = f
	g := livePhiFuncA
	if num() > 1 {
		g = livePhiFuncB
	}
	g(num())

	captured := func(a int) { work() }
	var q *func(int)
	if num() > 1 {
		q = &captured
	}
	_ = q
	func() { captured(num()) }()

	escaping := func(a int) { work() }
	var r *func(int)
	if num() > 1 {
		r = &escaping
	}
	use(r)
	func() { escaping(num()) }()

	var h holder
	m := holder.deadThunk
	if num() > 1 {
		m = holder.deadThunkAlt
	}
	_ = m
	h.deadThunk(1)
	h.deadThunk(1)
	h.deadThunk(1)
	h.deadThunk(1)
}

func calls() {
	funcPhis()
	deadPhiFuncA(num())
	deadPhiFuncB(num())
	deadPhiCallers()
	partial([3]int{num()})
	keyed([3]int{num()})
	constants([3]int{num()})
	namedType(arr{num()})
	namedFromUnnamed(arr{num()})
	nested([2][3]int{{num()}})
	empty(arr{num()})
	boxed([2]any{num()})
	holder{}.method([3]int{num()})
	parallel([3]int{num()}, [3]int{num()})
	bothBranches([3]int{num()})
	recursive([3]int{num()}, num())
	neverRead([3]int{num()})
	full([3]int{num()})
	blankAddr([3]int{num()})
	packageLit([3]int{num()})
	localLit()
	deadPointer(num())
	blankPointer(num())
	deadPhi(num())
	afterExit(num())
	livePointer(num())
	oneBranch([3]int{num()})
	ownElement([3]int{num()})
	elementAfter([3]int{num()})
	capturedVar([3]int{num()})
	readBefore([3]int{num()})
	use(stub([3]int{num()}))
	use(resultOfZero(num()))
	callers()
}

func init() { calls() }
