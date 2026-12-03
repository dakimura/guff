package a

// Generic callees, inferred and explicit: go/ssa converts each actual
// against the instantiated signature (`func(int)` for `g1(i)`), so an `int`
// actual is passed as is and no register is spent on a conversion to `T`.

import "fmt"

type GI interface{ M() }
type GT struct{}

func (GT) M() {}

func g1[T any](x T) int                 { return 0 }
func g2[T any](x, y T) int              { return 0 }
func g3[T, U any](x T, y U) int         { return 0 }
func gV[T any](xs ...T) int             { return 0 }
func gK[T any](k int, xs ...T) int      { return 0 }
func gS[T fmt.Stringer](x T) int        { return 0 }
func gI[T GI](x T) int                  { return 0 }
func gP[T any](x *T) int                { return 0 }
func gSl[S ~[]E, E any](s S, e E) int   { return 0 }
func gTwo() (int, string)               { return 1, "" }

func hOne(i int)            { var a [3]int; a[g1(i)] = 1 }
func hOneConst()            { var a [3]int; a[g1(2)] = 1 }
func hOneExplicit(i int)    { var a [3]int; a[g1[int](i)] = 1 }
func hOneAny(i int)         { var a [3]int; a[g1[any](i)] = 1 }
func hTwo(i, j int)         { var a [3]int; a[g2(i, j)] = 1 }
func hThree(i int, s string) { var a [3]int; a[g3(i, s)] = 1 }
func hMRV()                 { var a [3]int; a[g3(gTwo())] = 1 }
func hVar(i int)            { var a [3]int; a[gV(i, 2)] = 1 }
func hVarNone()             { var a [3]int; a[gV[int]()] = 1 }
func hK(i int)              { var a [3]int; a[gK(i, "a", "b")] = 1 }
func hIface(t GT)           { var a [3]int; a[gI(t)] = 1 }
func hPtr(p *int)           { var a [3]int; a[gP(p)] = 1 }
func hSl(s []int, i int)    { var a [3]int; a[gSl(s, i)] = 1 }
func hBefore(i int)         { g1(i); var a [3]int; a[i*2+1] = 1 }
func hBefore2(i int)        { g2(i, 3); var a [3]int; a[i*2+1] = 1 }
func hInTyped[U any](u U, i int) { var a [3]int; a[g1(u)+i] = 1 }
