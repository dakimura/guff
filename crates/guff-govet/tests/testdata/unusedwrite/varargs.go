package a

import "fmt"

// go/ssa packs a variadic tail written without `...` into a fresh slice
// (`new [N]T (varargs)`, one IndexAddr per element, then Slice), which guff-ssa
// does not build: these shapes pin the register numbers that follow such a
// call and the packed `tN...` / `nil:[]T...` the call prints. append's tail is
// packed too, with its element conversions. Not covered (DEFERRED): a chained
// multi-value call `va8(vaTwo())`, which go/ssa flattens with Extracts before
// packing (it and every register after it), and an inferred generic callee
// (`gVa(i, 2)`), whose arguments guff-ssa converts to the uninstantiated `T`.

type VaI interface{ M(xs ...int) int }
type VaT struct{}

func (VaT) M(xs ...int) int { return 0 }

func va8(x ...int) int        { return 0 }
func va9(k int, x ...int) int { return 0 }
func vaAny(x ...any) int      { return 0 }
func vaTwo() (int, int)       { return 1, 2 }

func vPrintln(i int)                  { fmt.Println("x", i); var a [3]int; a[i*2+1] = 1 }
func vCall()                          { var a [3]int; a[va8(1, 2)] = 1 }
func vCallNone()                      { var a [3]int; a[va8()] = 1 }
func vCallOne(i int)                  { var a [3]int; a[va8(i)] = 1 }
func vCallFixed(i int)                { var a [3]int; a[va9(i, 1, 2)] = 1 }
func vCallFixedNone(i int)            { var a [3]int; a[va9(i)] = 1 }
func vCallSpread(s []int)             { var a [3]int; a[va8(s...)] = 1 }
func vAny(i int)                      { var a [3]int; a[vaAny(i, "s", nil)] = 1 }
func vAnyExplicit(i int)              { var a [3]int; a[vaAny(any(i))] = 1 }
func vInvoke(x VaI)                   { var a [3]int; a[x.M(1, 2)] = 1 }
func vMethod(t VaT)                   { var a [3]int; a[t.M(1)] = 1 }
func vMethodPtr(t *VaT)               { var a [3]int; a[t.M(1)] = 1 }
func vClosure(i int)                  { g := func(xs ...int) int { return 0 }; var a [3]int; a[g(i, 1)] = 1 }
func vAppendBefore(s []int, i int)    { s = append(s, 1, 2); var a [3]int; a[i+len(s)] = 1 }
func vAppendIdx(s []int)              { var a [3]int; a[len(append(s, 1))] = 1 }
func vAppendNone(s []int, i int)      { s = append(s); var a [3]int; a[i+len(s)] = 1 }
func vAppendAny(s []any, i int)       { s = append(s, i, 1); var a [3]int; a[i+len(s)] = 1 }
func vAppendSpread(s, t []int, i int) { s = append(s, t...); var a [3]int; a[i+len(s)] = 1 }
func vAppendStr(b []byte, i int)      { b = append(b, "xy"...); var a [3]int; a[i+len(b)] = 1 }
func vDefer(i int)                    { defer fmt.Println(i, 2); var a [3]int; a[i*2+1] = 1 }
func vGo(i int)                       { go va8(i, 2); var a [3]int; a[i*2+1] = 1 }
func vPrintBuiltin(i int)             { println(i, 2); var a [3]int; a[i*2+1] = 1 }
func vSprintf(i int)                  { _ = fmt.Sprintf("%d", i); var a [3]int; a[i*2+1] = 1 }
func vNested(i int)                   { var a [3]int; a[va8(va8(i), 2)] = 1 }
func vErrorf(i int) error             { var a [3]int; a[i+1] = 1; return fmt.Errorf("%d %d", i, a[0]) }

// Type parameters: the callee's / slice's core type is variadic / a slice,
// and a value of type parameter type is boxed into `any`.
func gCore[F func(...int) int](f F, i int)       { var a [3]int; a[f(i, 1)] = 1 }
func gCoreBefore[F func(...int) int](f F, i int) { f(i, 1); var a [3]int; a[i*2+1] = 1 }
func gAppendCore[S ~[]int](s S, i int)           { s = append(s, 1, 2); var a [3]int; a[i+len(s)] = 1 }
func gAppendT[T any](s []any, x T, i int)        { s = append(s, x); var a [3]int; a[i+len(s)] = 1 }
func gAppendTnamed[T fmt.Stringer](s []fmt.Stringer, x T, i int) {
	s = append(s, x)
	var a [3]int
	a[i+len(s)] = 1
}
func gVaExplicit(i int) { var a [3]int; a[gVa[int](i, 2)] = 1 }

func gVa[T any](x ...T) int { return 0 }

// Index shapes go/ssa prints through other arms of Value.String().
func iMin(i, j int)             { var a [3]int; a[min(i, j)] = 1 }
func iMax(i, j int)             { var a [3]int; a[max(i, j, 2)] = 1 }
func iCap(s []int)              { var a [3]int; a[cap(s)] = 1 }
func iCopy(s, t []int)          { var a [3]int; a[copy(s, t)] = 1 }
func iRecv(c chan int)          { var a [3]int; a[<-c] = 1 }
func iSlice0(s []int)           { var a [3]int; a[s[0]] = 1 }
func iArrPtr(p *[4]int)         { var a [3]int; a[p[1]] = 1 }
func iLongKey(m map[string]int) { var a [3]int; a[m["a-key-longer-than-twenty-bytes"]] = 1 }
