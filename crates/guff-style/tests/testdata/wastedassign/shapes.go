// Package shapes has one function per shape that decides whether a function
// can hold a wasted store at all. guff builds SSA only for those that can, so
// a shape judged wrongly here loses its report.
package shapes

func use(...any) {}

func cond() bool { return true }

func num() int { return 1 }

func trim(s string) string { return s }

var global int

// Never wasted: every store is read next.
func plain(a int) int {
	x := a + 1
	y := x * 2
	return y
}

// The store in the branch is read below it.
func readBelowBranch() {
	x := num()
	use(x)
	if cond() {
		x = 2
	}
	use(x)
}

// Nothing below the branch can be reached from the store.
func branchReturns() {
	x := num()
	use(x)
	if cond() {
		x = 2
		return
	}
	use(x)
}

// The inner block falls through, the outer one returns.
func outerBranchReturns() {
	x := num()
	use(x)
	if cond() {
		if cond() {
			x = 2
		}
		return
	}
	use(x)
}

// The `return` is in the sibling branch and cuts nothing off.
func siblingReturns() {
	x := num()
	use(x)
	if cond() {
		x = 2
	} else {
		return
	}
	use(x)
}

// Both branches store; each store is read below.
func bothBranchesStore() {
	var x int
	if cond() {
		x = 1
	} else {
		x = 2
	}
	use(x)
}

func continueSkips() {
	x := num()
	for cond() {
		use(x)
		if cond() {
			x = 0
			break
		}
		x = 3
	}
}

// The outer variable is stored to after a shadowing one went out of scope.
func shadowed() {
	x := num()
	use(x)
	{
		x := num()
		use(x)
	}
	x = 3
}

func shadowedAndRead() {
	x := num()
	use(x)
	{
		x := num()
		use(x)
	}
	x = 3
	use(x)
}

// The next mention is in the statement's own right-hand side.
func ownOperand(s string) {
	s = trim(s)
}

func ownOperandRead(s string) string {
	s = trim(s)
	return s
}

func swap() {
	a, b := num(), num()
	a, b = b, a
	use(a)
}

func parens() {
	x := num()
	use(x)
	(x) = 2
}

func compound() {
	x := num()
	x += 2
	x++
}

func compoundRead() int {
	x := num()
	x += 2
	x++
	return x
}

func declared() {
	var x = num()
	x = 2
	use(x)
	var y, z = num(), num()
	use(z)
	y = 3
	use(y)
}

func loopCarried() {
	x := num()
	for cond() {
		use(x)
		x = num()
	}
}

func loopDead() {
	x := num()
	use(x)
	for cond() {
		x = num()
	}
}

func rangeAssign(xs []int) {
	i := num()
	use(i)
	for i = range xs {
	}
}

func rangeAssignRead(xs []int) {
	var i int
	for i = range xs {
	}
	use(i)
}

func selectAssign(ch, dh chan int) {
	v := num()
	use(v)
	select {
	case v = <-ch:
	case <-dh:
	}
}

func jumpsBack() {
	x := num()
top:
	use(x)
	x = 2
	if cond() {
		goto top
	}
}

func typeSwitch(v any) {
	switch y := v.(type) {
	case int:
		use(y)
		y = 5
	case string:
		use(y)
	}
}

func captured() {
	x := num()
	f := func() { use(x) }
	x = 2
	f()
}

func inLiteral() {
	use(func() {
		x := num()
		use(x)
		x = 2
	})
}

func parameterOfLiteral() {
	use(func(p int) {
		p = 2
	})
}

func addressTaken() {
	x := num()
	p := &x
	x = 2
	use(p)
}

func namedResult() (n int, err error) {
	n = 3
	if cond() {
		return 4, nil
	}
	return
}

func namedResultOverwritten() (n int) {
	n = 3
	return 4
}

func storesGlobal() {
	global = 1
	global = 2
}

func generic[T any](v, w T) {
	use(v)
	v = w
}

type box[T any] struct{ v T }

func (b box[T]) method(w T) {
	w = b.v
}

func callsGeneric() {
	generic(1, 2)
	box[int]{}.method(1)
}

// Upstream looks at declared functions only.
var initializer = func() int {
	x := num()
	use(x)
	x = 2
	return 1
}()

func _() {
	x := num()
	use(x)
	x = 2
}

// From here on, a block that shadows the variable keeps guff's name-based
// second look out of it, so that the control flow alone decides.

// The length of an array is a constant: nothing reads the array.
func onlyMeasured() int {
	x := [3]int{1}
	use(x)
	{
		x := num()
		use(x)
	}
	if cond() {
		x = [3]int{2}
	}
	return len(x)
}

func measuredSlice() int {
	x := []int{1}
	use(x)
	if cond() {
		x = []int{2}
	}
	return len(x)
}

// What follows an endless loop is out of reach, and so is its read.
func readAfterEndlessLoop() {
	x := num()
	{
		for {
		}
		x++
	}
	use(x)
}

func readAfterPanic() {
	x := num()
	use(x)
	{
		x := num()
		use(x)
	}
	if cond() {
		x = 2
		panic("no")
	}
	use(x)
}

// `break` leaves the switch, not the loop.
func breakLeavesSwitch() {
	x := num()
	use(x)
	for cond() {
		switch num() {
		case 1:
			x = 2
			break
		}
		use(x)
	}
}

func breakLeavesLoop() {
	x := num()
	for cond() {
		use(x)
		if cond() {
			x = 2
			break
		}
		x = 3
	}
}

func labelledContinue() {
	x := num()
outer:
	for cond() {
		use(x)
		for cond() {
			if cond() {
				x = 2
				continue outer
			}
		}
		x = 3
	}
}

// Every clause returns, so nothing below is reached.
func switchNeverFalls() int {
	x := num()
	use(x)
	{
		x := num()
		use(x)
	}
	if cond() {
		x = 2
		switch {
		case cond():
			return 1
		default:
			return 2
		}
	}
	return x
}

func switchMayFall() int {
	x := num()
	use(x)
	if cond() {
		x = 2
		switch {
		case cond():
			return 1
		}
	}
	return x
}

// The post statement stores before the condition reads.
func postStoresFirst() {
	for i := 0; i < 3; i = num() {
		use(i)
		i = 5
	}
}

func postReads() {
	for i := 0; i < 3; i++ {
		use(i)
		if cond() {
			i = 5
			continue
		}
	}
}

// Each iteration has a variable of its own.
func declaredInLoop() {
	for cond() {
		x := num()
		use(x)
		x = 2
	}
}

func rangeStoresFirst(xs []int) {
	var i int
	for i = range xs {
		use(i)
		i = 5
	}
}

// The body runs after each store to `i` and never lets control past the loop.
func rangeBodyReturns(xs []int) (i int) {
	n := num()
	use(n)
	{
		n := num()
		use(n)
	}
	for n = range xs {
		return 1
	}
	return n
}

func rangeBodyBreaks(xs []int) int {
	n := num()
	use(n)
	for n = range xs {
		break
	}
	return n
}

// A post statement runs after the body, and only if the body lets it.
func postAfterBreak() {
	y := num()
	use(y)
	for y = num(); cond(); y++ {
		break
	}
}

func postAfterStore() {
	y := num()
	use(y)
	for y = num(); cond(); y++ {
		y = 2
	}
}

func laterPostAfterStore() {
	y := num()
	use(y)
	if cond() {
		y = 3
	}
	for ; cond(); y++ {
		y = 2
	}
}

func postAfterContinue() {
	y := num()
	use(y)
	for y = num(); cond(); y++ {
		continue
	}
}

func postOnlyReads() {
	var x int
	for cond() {
		for ; cond(); use(x) {
			x = 5
		}
		x = 1
	}
}

func postOnlyReadsUnderShadow() {
	var x int
	{
		x := num()
		use(x)
	}
	for x = 1; cond(); use(x) {
		x = 5
	}
}

func storedTwiceAtOnce() {
	var x int
	x, x = 1, 2
	use(x)
}

// The literal's type mentions `x`; its body does not capture it.
func mentionedInSignature() {
	var x [2]int
	use(func(a [len(x)]int) {})
	x = [2]int{1}
}

// Read on the next iteration, through a type parameter.
func rangeOverTypeParameter[S ~[]int](s S) {
	var x int
	for cond() {
		for range s {
			use(x)
		}
		x = 1
	}
}

func makeOfTypeParameter[S ~[]int]() {
	var n int
	for cond() {
		_ = make(S, n)
		n = 1
	}
}

// Each iteration sets `y` afresh on the way into the clause.
func typeSwitchInRange(vs []any) {
	for _, v := range vs {
		switch y := v.(type) {
		case int:
			use(y)
			y = 5
		case string:
			use(y)
		}
	}
}

func typeSwitchInFor(v any) {
	for cond() {
		switch y := v.(type) {
		case int:
			use(y)
			y = 5
		}
	}
}

func typeSwitchInEndlessFor(v any) {
	for {
		switch y := v.(type) {
		case int:
			use(y)
			if cond() {
				y = 5
				continue
			}
			use(num())
		default:
			return
		}
	}
}

// The inner loop does carry the value.
func loopInTypeSwitch(v any) {
	for cond() {
		switch y := v.(type) {
		case int:
			for cond() {
				use(y)
				y = 5
			}
		}
	}
}
