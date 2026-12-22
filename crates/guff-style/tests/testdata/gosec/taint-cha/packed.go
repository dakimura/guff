// Package packed: append's tail is packed like any other variadic call's, and a
// synthetic wrapper hands on its own variadic parameter without packing it.
package packed

import (
	"os"
	"os/exec"
)

type job struct {
	args []string
	name string
}

// The packed tail ends doTaintedArgsFlowToReturn's walk: silent.
func appended(s string) []string {
	var out []string
	out = append(out, s)
	return out
}

func appendedTwo(s string) []string { return append([]string{"x"}, "y", s) }

// The first operand and a spread are not packed.
func appendedTo(xs []string) []string { return append(xs, "y") }

func appendedSpread(xs []string) []string { return append([]string{"x"}, xs...) }

func Returns() {
	_ = exec.Command(appended(os.Getenv("A"))[0])
	_ = exec.Command(appendedTwo(os.Getenv("A"))[0])
	_ = exec.Command(appendedTo([]string{os.Getenv("A")})[0])
	_ = exec.Command(appendedSpread([]string{os.Getenv("A")})[0])
}

// The same in a constructor.
func newAppended(dir string) *job {
	j := &job{}
	j.args = append(j.args, dir)
	return j
}

func newSpread(dirs []string) *job {
	j := &job{}
	j.args = append(j.args, dirs...)
	return j
}

func Constructors() {
	_ = exec.Command(newAppended(os.Getenv("A")).args[0])
	_ = exec.Command(newSpread([]string{os.Getenv("A")}).args[0])
}

// isTainted itself looks through the slice: reported.
func Direct() {
	var out []string
	out = append(out, "x", os.Getenv("A"))
	_ = exec.Command(out[0])
}

// Buffers: a non-constant length keeps the MakeSlice.
func gather(name string, bufs ...[]byte) {}

func fill(dst []byte, src ...string) {}

func Buffers(n int) {
	a := make([]byte, n)
	fill(a, "x", os.Getenv("A"))
	_ = exec.Command(string(a))

	b := make([]byte, n)
	gather(os.Getenv("A"), b)
	_ = exec.Command(string(b))

	c := make([]byte, n)
	gather("n", c, []byte(os.Getenv("A")))
	_ = exec.Command(string(c))

	d := make([]byte, n)
	_ = append([][]byte{[]byte(os.Getenv("A"))}, d)
	_ = exec.Command(string(d))

	e := make([]byte, n)
	_ = append(e, []byte(os.Getenv("A"))...)
	_ = exec.Command(string(e))
}

// Wrappers: an instantiation wrapper, a thunk, a bound method and a promotion.
func pick[T any](xs ...T) T { return xs[0] }

type T struct{}

func (T) Pick(xs ...string) string { return xs[0] }

type Outer struct{ T }

type picker interface{ Pick(xs ...string) string }

func Wrappers(p picker) {
	_ = exec.Command(pick(os.Getenv("A")))
	_ = exec.Command(pick("x", os.Getenv("A")))
	thunk := T.Pick
	_ = exec.Command(thunk(T{}, os.Getenv("A")))
	bound := T{}.Pick
	_ = exec.Command(bound("x", os.Getenv("A")))
	_ = exec.Command(Outer{}.Pick("x", os.Getenv("A")))
	promoted := Outer.Pick
	_ = exec.Command(promoted(Outer{}, "x", os.Getenv("A")))
	_ = exec.Command(p.Pick("x", os.Getenv("A")))
}

// The parameter side, through the same wrappers.
func run[T ~string](xs ...T) { _ = exec.Command(string(xs[0])) }

type R struct{}

func (R) Run(xs ...string) { _ = exec.Command(xs[0]) }

func WrapperCallers() {
	run("x", os.Getenv("A"))
	f := R.Run
	f(R{}, "x", os.Getenv("A"))
}

// A closure called where it is made is a static callee: a capturing literal and
// a method value. The edge goes to it alone, not to every func(string).
func (T) One(x string) string { return x }

func (*T) Ptr(x string) string { return x }

func (R) In(x string) { _ = exec.Command(x) }

func Closures(t *T, n int) {
	one := T{}.One
	_ = exec.Command(one(os.Getenv("A")))
	ptr := t.Ptr
	_ = exec.Command(ptr(os.Getenv("A")))
	in := R{}.In
	in(os.Getenv("A"))
	lit := func(xs ...string) string { return xs[n] }
	_ = exec.Command(lit("x", os.Getenv("A")))
	drop := func(a, b string) string { _ = n; return a }
	_ = exec.Command(drop("x", os.Getenv("A")))

	dirty := func(s string, _ int8) { _ = exec.Command(s, string(rune(n))) }
	clean := func(s string, _ int8) { _ = exec.Command(s, string(rune(n))) }
	dirty(os.Getenv("A"), 1)
	clean("ls", 1)

	made := func(s string) *job { return &job{name: s, args: make([]string, n)} }
	_ = exec.Command(made(os.Getenv("A")).name)
}

// Through a func-typed parameter every function of that signature is reached.
func dynamic(f func(string, int16)) { f(os.Getenv("A"), 1) }

func reached(s string, _ int16) { _ = exec.Command(s) }

func useDynamic() { dynamic(reached) }
