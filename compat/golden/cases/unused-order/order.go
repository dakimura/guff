package unusedorder

// Which finding of a line is reported first. `uniq-by-line` keeps only that one.
// Upstream reports in the order it first meets an object, declared or used.

var zv, av int

var mv, bv, nv string

const zc, ac = 1, 2

type pair struct{ zf, af int }

type mixed struct {
	used   int
	zg, ag int
}

func Use(p pair, m mixed) int { return m.used }

func zfunc() {}; func afunc() {}

type ztype int; type atype string

// A type written after two names is met between them.
var first, second later; type later struct{}

// Declared on a line where something met earlier stands behind it.
func earlyUser() { _ = metEarly }

var beforeIt, metEarly int

// Declarations inside a function are met by scope, and by name in a scope.
func Locals() {
	const zlocal, alocal = 1, 2
	type zt int; type at int
	{
		const zinner, ainner = 1, 2
	}
	func() {
		const zlit, alit = 1, 2
	}()
	if true {
		const zif, aif = 1, 2
	}
}

// A field and a function on one line.
type holder struct{ zh int }; func besideHolder() {}

func UseHolder(holder) {}

func (holder) zmethod() {}; func (holder) amethod() {}

// An unused function that calls another one further down the line.
func caller() { callee() }; func callee() {}

func callsBack() { fwdB(); fwdA() }

func fwdA() {}; func fwdB() {}
