// Package argtext: the source spelling upstream prints beside an
// `always receives` value is go/printer's rendering of the argument
// (`nodeStr`), looked up by the call's '(' (`callByPos`).
package argtext

import (
	"time"
	"unsafe"
)

const (
	k    = 3
	name = "n"
)

var (
	sink  int
	sinkS string
	sinkD time.Duration
	sinkU uintptr
	sinkL []int
	sinkP *T
	sinkC complex128
)

type T struct{ n int }

// Binary expressions are printed with go/printer's precedence spacing.
func bin(a int)   { sink += a }
func shift(a int) { sink += a }
func mul(a int)   { sink += a }
func mixed(a int) { sink += a }

func binCalls() {
	bin(k + 1)
	bin(k + 1)
	bin(k + 1)
	bin(k + 1)
	shift(1 << 3)
	shift(1 << 3)
	shift(1 << 3)
	shift(1 << 3)
	mul(k*2 + 1)
	mul(k*2 + 1)
	mul(k*2 + 1)
	mul(k*2 + 1)
	mixed(k*(2+1) - 1)
	mixed(k*(2+1) - 1)
	mixed(k*(2+1) - 1)
	mixed(k*(2+1) - 1)
}

// A string concatenation and a duration product.
func cat(s string)        { sinkS += s }
func dur(d time.Duration) { sinkD += d }

func otherCalls() {
	cat(name + "x")
	cat(name + "x")
	cat(name + "x")
	cat(name + "x")
	dur(2 * time.Second)
	dur(2 * time.Second)
	dur(2 * time.Second)
	dur(2 * time.Second)
}

// Calls with more than one argument, and conversions of composite types.
// slice and ptr stay silent upstream, and in guff.
func two(a int)          { sink += a }
func size(a uintptr)     { sinkU += a }
func slice(s []int)      { sinkL = s }
func ptr(p *T)           { sinkP = p }
func ln(a int)           { sink += a }
func cmplx(c complex128) { sinkC += c }

func callCalls() {
	var x int64
	two(max(1, 2))
	two(max(1, 2))
	two(max(1, 2))
	two(max(1, 2))
	size(unsafe.Sizeof(x))
	size(unsafe.Sizeof(x))
	size(unsafe.Sizeof(x))
	size(unsafe.Sizeof(x))
	slice([]int(nil))
	slice([]int(nil))
	slice([]int(nil))
	slice([]int(nil))
	ptr((*T)(nil))
	ptr((*T)(nil))
	ptr((*T)(nil))
	ptr((*T)(nil))
	ln(len("abc"))
	ln(len("abc"))
	ln(len("abc"))
	ln(len("abc"))
	cmplx(complex(1, 2))
	cmplx(complex(1, 2))
	cmplx(complex(1, 2))
	cmplx(complex(1, 2))
}

// Unary operators.
func neg(a int) { sink += a }
func xor(a int) { sink += a }

func unaryCalls() {
	neg(-k)
	neg(-k)
	neg(-k)
	neg(-k)
	xor(^0)
	xor(^0)
	xor(^0)
	xor(^0)
}

// defer and go call sites: go/ssa keys the call by its '(', not by the
// keyword, so the source spelling is found for them too.
func deferred(a int) { sink += a }
func spawned(a int)  { sink += a }
func both(a int)     { sink += a }

func deferCalls() {
	defer deferred(k)
	defer deferred(k)
	defer deferred(k)
	defer deferred(k)
	go spawned(k + 1)
	go spawned(k + 1)
	go spawned(k + 1)
	go spawned(k + 1)
	defer both(k)
	go both(k)
	both(k)
	defer both(k)
}

// A method called through defer.
type U struct{}

func (U) meth(a int) { sink += a }

func methCalls(u U) {
	defer u.meth(k)
	defer u.meth(k)
	u.meth(k)
	go u.meth(k)
}

// Spelled two ways: only the value is printed.
func twoWays(a int) { sink += a }

func twoWayCalls() {
	twoWays(k + 1)
	twoWays(k + 1)
	twoWays(4)
	defer twoWays(1 + k)
}

// A multi-line argument: go/printer, given an empty FileSet, prints it on
// one line.
func multi(a int) { sink += a }

func multiCalls() {
	multi(k +
		1)
	multi(k +
		1)
	multi(k +
		1)
	multi(k +
		1)
}

// Floats: constant.Value.String() prints them with %.6g, never as the exact
// fraction a float64 constant holds.
const weight = 0.2

var sinkF float64

func ewma(f float64)    { sinkF += f }
func half(f float64)    { sinkF += f }
func third(f float64)   { sinkF += f }
func huge(f float64)    { sinkF += f }
func cplx(c complex128) { sinkC += c }

func floatCalls() {
	ewma(weight)
	ewma(weight)
	ewma(weight)
	ewma(weight)
	half(1.5)
	half(1.5)
	half(1.5)
	half(1.5)
	third(1.0 / 3)
	third(1.0 / 3)
	third(1.0 / 3)
	third(1.0 / 3)
	huge(1e30)
	huge(1e30)
	huge(1e30)
	huge(1e30)
	cplx(0.1 + 2.5i)
	cplx(0.1 + 2.5i)
	cplx(0.1 + 2.5i)
	cplx(0.1 + 2.5i)
}

// A float result is printed the same way.
func ratio(b bool) float64 {
	if b {
		return 0.1
	}
	return 0.1
}
