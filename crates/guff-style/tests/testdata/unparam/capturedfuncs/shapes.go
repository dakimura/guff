// Shapes of unparam's capturedFuncs (mvdan.cc/unparam 394cd0a56cd5): func
// variables captured by closures, resolved through their Alloc and every
// FreeVar that binds it, possibly through nested closures and copies.
package capturedfuncs

import "os"

type T struct{ n int }

type tb struct{}

func (*tb) Run(name string, f func(t *tb)) bool { f(&tb{}); return true }

func run(f func()) { f() }

// A test-style helper whose result every nested caller drops.
func HelperIgnoredInSubtests(t *tb) {
	call := func(t *tb, args []string) *T {
		_ = args
		return &T{n: len(args)}
	}
	t.Run("a", func(t *tb) {
		t.Run("x", func(t *tb) { call(t, []string{"a"}) })
	})
	t.Run("b", func(t *tb) {
		t.Run("y", func(t *tb) { call(t, nil) })
	})
}

// Same, and one nested caller uses the result.
func HelperUsedInSubtest(t *tb) {
	call := func(t *tb, args []string) *T {
		_ = args
		return &T{n: len(args)}
	}
	t.Run("a", func(t *tb) {
		t.Run("x", func(t *tb) { call(t, []string{"a"}) })
	})
	t.Run("b", func(t *tb) {
		t.Run("y", func(t *tb) { println(call(t, nil)) })
	})
}

// Called directly through the variable in the declaring function, and from a
// single level of closure.
func DirectAndNested() {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	run(func() { n, _ := get(); println(n) })
	n, _ := get()
	println(n)
}

// The variable's address escapes, so nothing is resolved.
func AddressEscapes() {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	keep(&get)
	run(func() { n, _ := get(); println(n) })
	run(func() { n, _ := get(); println(n) })
}

func keep(p *func() (*T, string)) { _ = p }

// Two different funcs are assigned at the top level.
func TwoFuncsTopLevel(b bool) {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	if b {
		get = func() (*T, string) { return &T{n: 2}, "bar" }
	}
	run(func() { n, _ := get(); println(n) })
	run(func() { n, _ := get(); println(n) })
}

// nil is assigned later, which still resolves.
func NilAssigned() {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	run(func() { n, _ := get(); println(n) })
	run(func() { n, _ := get(); println(n) })
	run(func() { get = nil })
}

// A captured var receives a func from elsewhere: the func is pinned as a
// local variable.
func StoredIntoOtherVar() {
	var dst func(x int)
	src := func(x int) { println("src") }
	run(func() { dst = src })
	run(func() { dst(1) })
	run(func() { dst(2) })
}

// The func is stored through a pointer.
func storeThrough(p *func(x int)) {
	*p = pinnedByPointer
}

func pinnedByPointer(x int) { println("ptr") }

func UsesStoreThrough() {
	var fn func(x int)
	storeThrough(&fn)
	fn(1)
}

// A copy of a copy, two closure levels down.
func CopyOfCopy() {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	get2 := get
	get3 := get2
	run(func() { run(func() { n, _ := get3(); println(n) }) })
	run(func() { run(func() { n, _ := get2(); println(n) }) })
	run(func() { get3 = nil; get2 = nil })
}

// A capturing literal behind the variable.
func CapturingLiteral(prefix string) {
	get := func(s string) (string, error) { return prefix + s, nil }
	run(func() { s, _ := get("a"); println(s) })
	run(func() { s, _ := get("b"); println(s) })
}

// A plain function, not a literal, behind the variable.
func namedHelper(x int) (int, string) { return x, "n" }

func NamedFuncVar() {
	get := namedHelper
	run(func() { n, _ := get(1); println(n) })
	run(func() { n, _ := get(2); println(n) })
	get = nil
}

// The variable is passed on as a value from a nested closure.
func PassedOnFromClosure() {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	run(func() { use(get) })
	run(func() { n, _ := get(); println(n) })
	run(func() { n, _ := get(); println(n) })
}

func use(f func() (*T, string)) { _ = f }

// A captured var that is never a func: nothing to resolve.
func NotAFunc() {
	x := 1
	run(func() { x++ })
	println(x)
}

// Always the same constant argument through a captured var.
func ConstThroughCapture() {
	add := func(a, b int) int { return a + b }
	run(func() { println(add(1, 2)) })
	run(func() { println(add(3, 2)) })
	run(func() { println(add(4, 2)) })
	run(func() { println(add(5, 2)) })
}

// A method value bound into a captured var.
type S struct{ n int }

func (s *S) get(x int) (int, string) { return s.n + x, "s" }

func BoundMethodCaptured(s *S) {
	get := s.get
	run(func() { n, _ := get(1); println(n) })
	run(func() { n, _ := get(2); println(n) })
	get = nil
}

// Code after a call that never returns is deleted upstream: the dead
// reassignment neither unresolves the variable nor pins the other func.
func deadHelper(t *tb, n int) { _ = t }

func deadOther(t *tb, n int) { _ = t; _ = n }

func DeadReassign(t *tb, fail bool) {
	check := deadHelper
	t.Run("a", func(t *tb) { check(t, 1) })
	t.Run("b", func(t *tb) { check(t, 1) })
	t.Run("c", func(t *tb) { check(t, 1) })
	t.Run("d", func(t *tb) { check(t, 1) })
	if fail {
		panic("no")
		check = deadOther
	}
}

// The same with a literal, whose signature the dead store would pin.
func DeadReassignLit(t *tb, fail bool) {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	t.Run("a", func(t *tb) { n, _ := get(); println(n) })
	t.Run("b", func(t *tb) { n, _ := get(); println(n) })
	if fail {
		panic("no")
		get = func() (*T, string) { return &T{n: 2}, "bar" }
	}
}

// A dead closure binding the variable.
func DeadClosureBinds(t *tb, fail bool) {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	t.Run("a", func(t *tb) { n, _ := get(); println(n) })
	t.Run("b", func(t *tb) { n, _ := get(); println(n) })
	if fail {
		panic("no")
		run(func() { get = nil; _ = &get })
	}
}

// A dead store of a literal into a field.
type holder struct{ f func(x int) }

func DeadFieldStore(h *holder, fail bool) {
	if fail {
		panic("no")
		h.f = func(x int) { println("dead") }
	}
}

// The same three after os.Exit, which ends a block only through the
// ctrlflow no-return facts upstream's buildssa hands to go/ssa.
func ExitReassign(t *tb, fail bool) {
	check := deadHelper
	t.Run("a", func(t *tb) { check(t, 1) })
	t.Run("b", func(t *tb) { check(t, 1) })
	t.Run("c", func(t *tb) { check(t, 1) })
	t.Run("d", func(t *tb) { check(t, 1) })
	if fail {
		os.Exit(1)
		check = deadOther
	}
}

func ExitReassignLit(t *tb, fail bool) {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	t.Run("a", func(t *tb) { n, _ := get(); println(n) })
	t.Run("b", func(t *tb) { n, _ := get(); println(n) })
	if fail {
		os.Exit(1)
		get = func() (*T, string) { return &T{n: 2}, "bar" }
	}
}

func ExitClosureBinds(t *tb, fail bool) {
	get := func() (*T, string) { return &T{n: 1}, "foo" }
	t.Run("a", func(t *tb) { n, _ := get(); println(n) })
	t.Run("b", func(t *tb) { n, _ := get(); println(n) })
	if fail {
		os.Exit(1)
		run(func() { get = nil; _ = &get })
	}
}

func ExitFieldStore(h *holder, fail bool) {
	if fail {
		os.Exit(1)
		h.f = func(x int) { println("dead") }
	}
}

func ExitStoreIntoCaptured(fail bool) {
	var dst func(x int)
	src := func(x int) { println("src") }
	run(func() { dst(1) })
	run(func() { dst(2) })
	if fail {
		os.Exit(1)
		dst = src
	}
}
