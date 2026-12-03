package a

// A chained multi-value call `f(g())`: go/ssa flattens the tuple into one
// Extract per result before converting each to its formal and packing a
// variadic tail, so the call prints `f(t2, t3)` and the registers after it
// count the Extracts. One shape per arm of emitCallArgs: plain, variadic
// (all results packed, or a fixed parameter first), conversions to an
// interface formal / element, static and interface methods, closures,
// go/defer, fmt and builtin print, and a nested chain.

import "fmt"

type MI interface{ M(xs ...int) int }
type MT struct{}

func (MT) M(xs ...int) int  { return 0 }
func (MT) N(a, b int) int   { return 0 }
func (*MT) P(xs ...int) int { return 0 }

func m8(x ...int) int          { return 0 }
func m9(k int, x ...int) int   { return 0 }
func mAny(x ...any) int        { return 0 }
func mTwoAny(a, b any) int     { return 0 }
func mTwoArgs(a, b int) int    { return 0 }
func mTwo() (int, int)         { return 1, 2 }
func mThree() (int, int, int)  { return 1, 2, 3 }
func mPair() (int, error)      { return 1, nil }
func mIE(x int, e error) int   { return 0 }
func mIA(x int, e any) int     { return 0 }

func rPlain()              { var a [3]int; a[mTwoArgs(mTwo())] = 1 }
func rVariadic()           { var a [3]int; a[m8(mTwo())] = 1 }
func rVariadicThree()      { var a [3]int; a[m8(mThree())] = 1 }
func rFixedTail()          { var a [3]int; a[m9(mTwo())] = 1 }
func rFixedTailThree()     { var a [3]int; a[m9(mThree())] = 1 }
func rAnyTail()            { var a [3]int; a[mAny(mTwo())] = 1 }
func rAnyTwo()             { var a [3]int; a[mTwoAny(mTwo())] = 1 }
func rIfaceParam()         { var a [3]int; a[mIA(mPair())] = 1 }
func rErrParam()           { var a [3]int; a[mIE(mPair())] = 1 }
func rInvoke(x MI)         { var a [3]int; a[x.M(mTwo())] = 1 }
func rMethod(t MT)         { var a [3]int; a[t.M(mTwo())] = 1 }
func rMethodN(t MT)        { var a [3]int; a[t.N(mTwo())] = 1 }
func rMethodPtr(t *MT)     { var a [3]int; a[t.P(mTwo())] = 1 }
func rBefore(i int)        { m8(mTwo()); var a [3]int; a[i*2+1] = 1 }
func rBeforePlain(i int)   { mTwoArgs(mTwo()); var a [3]int; a[i*2+1] = 1 }
func rDefer(i int)         { defer m8(mTwo()); var a [3]int; a[i*2+1] = 1 }
func rGo(i int)            { go mTwoArgs(mTwo()); var a [3]int; a[i*2+1] = 1 }
func rPrintln(i int)       { fmt.Println(mTwo()); var a [3]int; a[i*2+1] = 1 }
func rClosure(i int)       { g := func(x, y int) int { return 0 }; var a [3]int; a[g(mTwo())] = 1 }
func rBuiltinPrint(i int)  { println(mTwo()); var a [3]int; a[i*2+1] = 1 }
func rSpread(s []int)      { var a [3]int; a[m8(s...)] = 1 }
func rNested(i int)        { var a [3]int; a[m8(mTwoArgs(mTwo()), i)] = 1 }
func rConvRet()            { var a [3]int; a[uint8(m8(mTwo()))] = 1 }
