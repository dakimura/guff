// Which identifiers in a body make a parameter "used". Every shape here goes
// through the same per-body name scan (V9-96 replaced a set of every
// identifier with a scan that stops once all candidates are seen), so each
// one pins a branch of that scan.
package usedidents

var DoWork func()

var sink int

// Reported: `b` and `d` are unused. `a` and `c` are used, and the order of
// the two reports follows the parameter list.
func someUsed(a, b, c, d int) {
	sink = a + c
	DoWork()
}

// Silent: every parameter is used, the first one late in the body.
func allUsed(a, b int) {
	sink = b
	DoWork()
	sink = a
}

// Silent: all parameters are blank.
func allBlank(_ int, _ string) {
	DoWork()
}

// Reported: `x` is only spelled after a return, which no live block covers.
func onlyDead(x int) int {
	DoWork()
	return 1
	sink = x
	return 2
}

// Silent: `y` is spelled after the return as well as before it.
func deadAndLive(y int) int {
	sink = y
	DoWork()
	return 1
	sink = y
	return 2
}

// Silent: the first spelling of `t` is dead, a later one is live.
func deadThenLive(t int, c bool) int {
	if c {
		return 1
		sink = t
	}
	sink = t
	return 2
}

// Silent: both parameters are seen in the first statement, so the scan can
// stop there; nothing after it may matter.
func usedEarly(a, b int) {
	sink = a + b
	DoWork()
	for i := 0; i < 3; i++ {
		sink += i
	}
}

// Silent: only a nested func literal reads `z`.
func nestedOnly(z int) {
	f := func() {
		sink = z
	}
	DoWork()
	f()
}

// Silent: `v` is used inside a composite literal.
func inComposite(v int) {
	s := []int{v}
	sink = len(s)
	DoWork()
}

// Reported: `p` is unused even though `q` is used many times.
func manyUsesOfOne(p, q int) {
	sink = q
	sink = q * q
	if q > 0 {
		sink = q
	}
	DoWork()
}

func Calls() {
	someUsed(1, 2, 3, 4)
	someUsed(5, 6, 7, 8)
	allUsed(1, 2)
	allBlank(1, "")
	sink = onlyDead(1)
	sink = deadAndLive(1)
	nestedOnly(1)
	sink = deadThenLive(1, true)
	sink = deadThenLive(2, false)
	usedEarly(1, 2)
	inComposite(1)
	manyUsesOfOne(1, 2)
	manyUsesOfOne(3, 4)
}
