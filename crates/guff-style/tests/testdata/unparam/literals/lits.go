// Package literals: `always receives` on func literals. Upstream's checkFunc
// runs alwaysReceivedConst over every function, a literal included, with the
// literal's call sites resolved through findFunction (a local, a captured
// variable, an immediately-called literal).
package literals

var sink int

// Four calls, all with 1: a always receives 1.
func fourSame() {
	f := func(a, b int) { sink += a + b }
	f(1, 2)
	f(1, 3)
	f(1, 4)
	f(1, 5)
}

// Three calls: too few to say.
func threeSame() {
	f := func(a, b int) { sink += a + b }
	f(1, 2)
	f(1, 3)
	f(1, 4)
}

// One call differs.
func oneDiffers() {
	f := func(a, b int) { sink += a + b }
	f(1, 2)
	f(1, 3)
	f(2, 4)
	f(1, 5)
}

// Spelled two ways: the value in parentheses.
const one = 1

func spelledTwoWays() {
	f := func(a, b int) { sink += a + b }
	f(one, 2)
	f(one, 3)
	f(1, 4)
	f(one, 5)
}

// Spelled one way through a named constant.
func spelledOneWay() {
	f := func(a, b int) { sink += a + b }
	f(one, 2)
	f(one, 3)
	f(one, 4)
	f(one, 5)
}

// Variadic tail nobody fills: always receives nil.
func variadicNil() {
	f := func(a int, rest ...string) { sink += a + len(rest) }
	f(1)
	f(2)
	f(3)
	f(4)
}

// Variadic tail filled once.
func variadicFilled() {
	f := func(a int, rest ...string) { sink += a + len(rest) }
	f(1)
	f(2)
	f(3, "x")
	f(4)
}

// The literal escapes to another function: its signature is required.
func escapes(g func(func(int))) {
	f := func(a int) { sink += a }
	f(1)
	f(1)
	f(1)
	f(1)
	g(f)
}

// defer and go calls are call sites too.
func deferAndGo() {
	f := func(a, b int) { sink += a + b }
	defer f(7, 1)
	go f(7, 2)
	f(7, 3)
	f(7, 4)
}

// A literal capturing an outer variable is a MakeClosure.
func closure() {
	x := 0
	f := func(a, b int) { x += a + b }
	f(3, 1)
	f(3, 2)
	f(3, 3)
	f(3, 4)
	sink = x
}

// Called through a captured variable from a nested literal.
func captured() {
	var f func(a, b int)
	f = func(a, b int) { sink += a + b }
	g := func() {
		f(9, 1)
		f(9, 2)
		f(9, 3)
		f(9, 4)
	}
	g()
}

// Immediately called literals are each called once.
func immediate() {
	func(a int) { sink += a }(1)
	func(a int) { sink += a }(1)
	func(a int) { sink += a }(1)
	func(a int) { sink += a }(1)
}

// A parameter shadowing an outer one, with a constant always passed.
func shadow(a int) {
	f := func(a int) { sink += a }
	f(5)
	f(5)
	f(5)
	f(5)
}

// A literal in an exported function is named Exported$1: upstream treats
// it as exported and stays silent.
func Exported() {
	f := func(a, b int) { sink += a + b }
	f(1, 2)
	f(1, 3)
	f(1, 4)
	f(1, 5)
}

type T struct{}

// A literal in an exported method is named Run$1: exported too.
func (T) Run() {
	f := func(a, b int) { sink += a + b }
	f(1, 2)
	f(1, 3)
	f(1, 4)
	f(1, 5)
}

// A literal in an unexported method is named run$1.
func (T) run() {
	f := func(a, b int) { sink += a + b }
	f(1, 2)
	f(1, 3)
	f(1, 4)
	f(1, 5)
}

// Unused and constant: the constant wins the message.
func unusedConst() {
	f := func(a, b int) { sink += b }
	f(1, 2)
	f(1, 3)
	f(1, 4)
	f(1, 5)
}

// Strings, nil and interfaces.
func otherConsts() {
	f := func(s string, p *int, v any, b int) { sink += len(s) + b; _ = p; _ = v }
	f("x", nil, 1, 1)
	f("x", nil, 1, 2)
	f("x", nil, 1, 3)
	f("x", nil, 1, 4)
}

// Package-level var initializer: the literal lives under init.
var initLit = func() int {
	f := func(a, b int) int { return a + b }
	return f(1, 2) + f(1, 3) + f(1, 4) + f(1, 5)
}()

// Nested literal inside a literal.
func nested() {
	outer := func() {
		f := func(a, b int) { sink += a + b }
		f(2, 1)
		f(2, 2)
		f(2, 3)
		f(2, 4)
	}
	outer()
}

// Results: constant result and always-receives together.
func withResult() {
	f := func(a, b int) error { sink += a + b; return nil }
	_ = f(1, 2)
	_ = f(1, 3)
	_ = f(1, 4)
	_ = f(1, 5)
	sink += initLit
}

// Reassigned variable: two literals, so neither is a static callee.
func reassigned(c bool) {
	f := func(a int) { sink += a }
	if c {
		f = func(a int) { sink -= a }
	}
	f(1)
	f(1)
	f(1)
	f(1)
}

func fatal() { panic("x") }

// A literal written after a call that never returns: upstream still builds
// it (AnonFuncs), and the calls in its body are live call sites.
func deadLit() {
	panic("x")
	func() {
		f := func(a int) { sink += a }
		f(4)
		f(4)
		f(4)
		f(4)
	}()
}

// A helper whose only calls sit inside such a literal.
func deadHelper(a int) { sink += a }

func deadCaller() {
	fatal()
	func() {
		deadHelper(6)
		deadHelper(6)
		deadHelper(6)
		deadHelper(6)
	}()
}

// A helper with one non-constant call inside a dead literal.
func deadVaried(a int) { sink += a }

func deadVariedCaller(x int) {
	deadVaried(6)
	deadVaried(6)
	deadVaried(6)
	deadVaried(6)
	panic("x")
	func() {
		deadVaried(x)
	}()
}

