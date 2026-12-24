package lit

// Partial array literals. go/ssa builds every literal in a temporary, loads it
// and stores the value, so assigning one writes no element of the variable:
// only the later `x[i] = v` is reported, and the registers its index prints
// count the temporary. honnef's IR, which guff's shared program follows, fills
// the variable in place.

type litS struct {
	f int
	n *litS
	a [3]int
}

type litArr [3]int
type litU struct{ f int }

func litNum() int       { return 1 }
func litCond() bool     { return true }
func litInt(b bool) int { return 1 }

// The assignment alone.

func litParam(a [3]int) { a = [3]int{1} }

func litLocal() {
	a := [3]int{1}
	a = [3]int{litNum()}
	var b = [3]int{1: 2}
	b = [...]int{2: 5}
	_, _ = a, b
}

func litParallel(a, b [3]int, i int) {
	a, i = [3]int{1}, litNum()
	a, b = [3]int{b[1]}, [3]int{a[0], a[1]}
	_, a = i, [3]int{1}
}

func litField(s litS, m [2][3]int) {
	s.a = [3]int{1}       // want field a
	m[1] = [3]int{1}      // want array index 1
	s = litS{a: [3]int{1}}
}

// Followed by the only other use, a write through an element.

func litThenWrite(a [3]int) {
	a = [3]int{1}
	a[0] = 1 // want
}

func litThenWriteInit() {
	a := [3]int{litNum(), 2}
	a[1] = 1 // want
}

func litThenRead(a [3]int) int {
	a = [3]int{1}
	a[0] = 1
	return a[1]
}

func litThenWhole(a [3]int) [3]int {
	a = [3]int{1}
	a[0] = 1
	return a
}

func litOfItself(a [3]int) {
	a = [3]int{a[2]}
	a[0] = 1
}

func litThenAddr() *[3]int {
	a := [3]int{1}
	a[0] = 1
	return &a
}

func litFull(a, b, c [3]int) {
	a = [3]int{1, 2, 3}
	a[0] = 1 // want
	b = [3]int{}
	b[0] = 1 // want
	c = [3]int{2: 1}
	c[0] = 1 // want
}

func litThroughPointer() {
	p := &[3]int{}
	*p = [3]int{1}
	p[1] = 1 // want
}

// Registers: a variable only read and assigned whole is lifted once the
// literal is out of it, φs included.

func litReg(z [3]int) {
	x := [3]int{litNum()}
	_ = x
	z[litNum()*2] = 1
}

func litRegTwo(z [3]int) {
	var x, y [3]int
	x, y = [3]int{y[1]}, [3]int{x[0]}
	_, _ = x, y
	z[litNum()*2] = 1
}

func litRegNested(z [3]int) {
	x := [2][3]int{{litNum()}}
	x = [2][3]int{1: {1: litNum()}}
	y := [2]litS{1: {a: [3]int{1}}}
	s := [][3]int{2: {1}, {litNum(), 1}}
	p := [2]*[3]int{{1}}
	_, _, _, _ = x, y, s, p
	z[litNum()*2] = 1
}

func litRegConv(z [3]int) {
	x := [3]any{litNum(), "x"}
	var i int
	x, i = [3]any{1: [3]int{1}}, litNum()
	_ = x
	z[i*2] = 1
}

func litRegNamed(z [3]int) {
	var a litArr = [3]int{1}
	a = litArr{litNum()}
	a = litArr([3]int{1})
	_ = a
	z[litNum()*2] = 1
}

func litRegNamedZero(z [3]int) {
	var a litArr = [3]int{}
	_ = a
	z[litNum()*2] = 1
}

func litRegNamedZeroStruct(z [3]int) {
	var u litU = struct{ f int }{}
	u = struct{ f int }{f: 1}
	_ = u
	z[litNum()*2] = 1
}

func litRegBranch(z [3]int) {
	x := [3]int{litInt(litCond() && litNum() > 1)}
	_ = x
	z[litNum()*2] = 1
}

func litRegPhi(z [3]int) [3]int {
	var x [3]int
	if litCond() {
		x = [3]int{1}
	}
	z[litNum()*2] = 1
	return x
}

func litRegLoop(z [3]int) {
	var x [3]int
	for litCond() {
		x = [3]int{x[1]}
	}
	z[litNum()*2] = 1
}

func litRegTypeParam[P ~[3]int](z [3]int, q P) {
	q = P{litNum()}
	q = [3]int{1}
	q = P{}
	z[litNum()*2] = 1
}

func litRegClosure(z [3]int) {
	func() {
		x := [3]int{litNum()}
		_ = x
		z[litNum()*2] = 1
	}()
	var y [3]int
	x := [3]int{litNum()}
	_ = x
	y[litNum()*2] = 1
}

func litRegRangeFunc(z [3]int, seq func(func() bool)) {
	for range seq {
		x := [3]int{1}
		_ = x
	}
	if litCond() {
		z[litNum()*2] = 1
	}
	for range litNum() {
		z = [3]int{1}
	}
}

func litRangeFuncThenLoop(z [3]int, seq func(func() bool)) {
	for range seq {
	}
	for range litNum() {
	}
	z[litNum()*2] = 1
}

// Fresh values only a dead φ would read: the assignment is the variable's last.

func deadPhiLoop(p *litS) {
	for litCond() {
		p = &litS{f: 1} // want
	}
}

func deadPhiNested(p *litS) {
	for {
		p = &litS{n: &litS{}} // want
		if litCond() {
			break
		}
	}
}

func deadPhiBranch(p *litS) {
	if litCond() {
		p = &litS{f: 1} // want
	} else {
		p = &litS{f: 2} // want
	}
	_ = p
}

func livePhiLoop(p *litS) *litS {
	for litCond() {
		p = &litS{f: 1}
	}
	return p
}

func livePhiField(p *litS) int {
	for litCond() {
		p = &litS{f: 1}
	}
	return p.f
}

func deadPhiSelf(p *litS) {
	for litCond() {
		p = &litS{f: 1}
		p.n = p // want
	}
}

func litRegPointerElem(z [3]int) {
	x := [3]*[3]litArr{{2: [3]int{}}}
	y := [3]*[3][2]int{{2: {litNum()}}}
	_, _ = x, y
	z[litNum()*2] = 1
}

func litRegDeadCode(x, y litArr, z [3]int) litArr {
	if litCond() {
		return y
		x = [3]int{}
	}
	x = y
	z[litNum()*2] = 1
	return x
}

func litRegSameVar(x, y, z [3]int) [3]int {
	x, x = y, [3]int{1}
	z[litNum()*2] = 1
	return x
}
