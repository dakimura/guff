package gocritic

import "io"

type ptcS struct{}

// Slices, the shape that was silently dropped.
func ptcSlice(a []byte, b []byte) {}

func ptcSliceRes(a []byte, b []byte) []byte { return nil }

func ptcSliceMixed(a, b []byte, c []byte, d int) {}

// Arrays: equal length combines, different length does not.
func ptcArray(a [3]int, b [3]int) {}

func ptcArrayDiff(a [3]int, b [4]int) {}

func ptcArrayDiffThen(a [3]int, b [4]int, c int, d int) {}

// Maps and channels.
func ptcMap(a map[string]int, b map[string]int) {}

func ptcChan(a chan int, b chan int) {}

func ptcChanRecv(a <-chan int, b <-chan int) {}

func ptcChanDir(a <-chan int, b chan<- int) {}

func ptcChanDirThen(a <-chan int, b chan<- int, c, d string) {}

// Function, interface and struct types.
func ptcFunc(a func(int) error, b func(int) error) {}

func ptcIface(a interface{}, b interface{}) {}

func ptcIfaceM(a interface{ M() }, b interface{ M() }) {}

func ptcAny(a any, b any) {}

func ptcStruct(a struct{}, b struct{}) {}

func ptcStructF(a struct{ X int }, b struct{ X int }) {}

// Pointers, selectors, generics instantiations.
func ptcPtr(a *ptcS, b *ptcS, c io.Reader, d io.Reader) {}

func ptcSliceOfPtr(a []*ptcS, b []*ptcS) {}

// Variadic: only the last param may be variadic, so nothing merges with it.
func ptcVariadic(a int, b ...int) {}

func ptcVariadicPrefix(a int, b int, c ...int) {}

// Generics.
func ptcGeneric[T any](a T, b T) {}

func ptcGeneric2[T any, U comparable](a []T, b []T) U { var u U; return u }

func ptcGenericInst[T any](a []T, b []T, m map[string]T) {}

// Methods.
func (s ptcS) ptcMethod(a []string, b []string) {}

func (s *ptcS) ptcMethodPtr(a, b int, c int) (x, y int) { return }

// Results only.
func ptcResults() (a []byte, b []byte) { return }

func ptcResultsErr() (n int, m int, err error) { return }

// Both.
func ptcBoth(a int, b int) (x int, y int) { return }

// Nothing to merge.
func ptcSingle(a []byte) {}

func ptcUnnamed([]byte, []byte) {}

func ptcUnnamedRes() ([]byte, []byte) { return nil, nil }

func ptcNone() {}

// Multi-line params are skipped, results still checked.
func ptcMultiLine(
	a []byte,
	b []byte,
) (x []int, y []int) {
	return
}

// Parenthesized types.
func ptcParen(a (int), b (int)) {}

// Function returning a function.
func ptcRetFunc(a int, b int) func(int) int { return nil }

func ptcRetFuncs(a int, b int) (func(), error) { return nil, nil }

// Nested func types with params.
func ptcNested(f func(a int, b int), g func(a int, b int)) {}

// Func type params that are function types themselves with results.
func ptcFuncRes(a func() (int, error), b func() (int, error)) {}

// A comment inside.
func ptcComment(a /* x */ int, b int) {}
