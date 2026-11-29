// Upstream's sortslice testdata (x/tools v0.52.0), plus the shapes it leaves
// out: each SuggestedFix branch (array, pointer to slice, nullary function
// returning a slice) and the near misses that report without a fix.
package a

import (
	"sort"

	"example.com/sortslice/other"
)

// IncorrectSort tries to sort an integer.
func IncorrectSort() {
	i := 5
	sortFn := func(i, j int) bool { return false }
	sort.Slice(i, sortFn)         // want "sort.Slice's argument must be a slice; is called with int"
	sort.SliceStable(i, sortFn)   // want "sort.SliceStable's argument must be a slice; is called with int"
	sort.SliceIsSorted(i, sortFn) // want "sort.SliceIsSorted's argument must be a slice; is called with int"
}

// CorrectSort sorts integers. It should not produce a diagnostic.
func CorrectSort() {
	s := []int{2, 3, 5, 6}
	sortFn := func(i, j int) bool { return s[i] < s[j] }
	sort.Slice(s, sortFn)
	sort.SliceStable(s, sortFn)
	sort.SliceIsSorted(s, sortFn)
}

// CorrectInterface sorts an interface with a slice
// as the concrete type. It should not produce a diagnostic.
func CorrectInterface() {
	var s interface{}
	s = interface{}([]int{2, 1, 0})
	sortFn := func(i, j int) bool { return s.([]int)[i] < s.([]int)[j] }
	sort.Slice(s, sortFn)
	sort.SliceStable(s, sortFn)
	sort.SliceIsSorted(s, sortFn)
}

type slicecompare interface {
	compare(i, j int) bool
}

type intslice []int

func (s intslice) compare(i, j int) bool {
	return s[i] < s[j]
}

// UnderlyingInterface sorts an interface with a slice
// as the concrete type. It should not produce a diagnostic.
func UnderlyingInterface() {
	var s slicecompare
	s = intslice([]int{2, 1, 0})
	sort.Slice(s, s.compare)
	sort.SliceStable(s, s.compare)
	sort.SliceIsSorted(s, s.compare)
}

type mySlice []int

// UnderlyingSlice sorts a type with an underlying type of
// slice of ints. It should not produce a diagnostic.
func UnderlyingSlice() {
	s := mySlice{2, 3, 5, 6}
	sortFn := func(i, j int) bool { return s[i] < s[j] }
	sort.Slice(s, sortFn)
	sort.SliceStable(s, sortFn)
	sort.SliceIsSorted(s, sortFn)
}

// FunctionResultsAsArguments passes a function which returns two values
// that satisfy sort.Slice signature. It should not produce a diagnostic.
func FunctionResultsAsArguments() {
	s := []string{"a", "z", "ooo"}
	sort.Slice(less(s))
	sort.Slice(lessPtr(s)) // want `sort.Slice's argument must be a slice; is called with \(\*\[\]string,.*`
	sort.Slice(lessInt(s)) // tuple whose first element is not a slice either
}

func less(s []string) ([]string, func(i, j int) bool) {
	return s, func(i, j int) bool {
		return s[i] < s[j]
	}
}

func lessPtr(s []string) (*[]string, func(i, j int) bool) {
	return &s, func(i, j int) bool {
		return s[i] < s[j]
	}
}

func lessInt(s []string) (int, func(i, j int) bool) {
	return len(s), func(i, j int) bool { return false }
}

// ---- guff additions ----

var lessFn = func(i, j int) bool { return false }

type sliceAlias = []int

type point struct{ x, y int }

// Silent: every argument here is a slice or an interface underneath.
func Silent[T any, S ~[]int](t T, sl S) {
	var al sliceAlias
	sort.Slice(al, lessFn)
	var e error
	sort.Slice(e, lessFn)
	sort.Slice(t, lessFn)  // type parameter: underlying is its constraint interface
	sort.Slice(sl, lessFn) // so is this one
	sort.Slice(other.Names(), lessFn)
	sort.Slice(nil, lessFn)
}

// Arrays get "[:]".
func Arrays() {
	var a [3]int
	sort.Slice(a, lessFn)
	sort.SliceStable((a), lessFn)
	var ps [2]point
	sort.SliceIsSorted(ps, lessFn)
	var os [4]other.T
	sort.Slice(os, lessFn)
	pa := &a
	sort.Slice(*pa, lessFn) // go/printer parenthesizes: (*pa)[:]
	var st struct{ arr [2]int }
	sort.Slice(st.arr, lessFn)
}

// Pointers to a slice get "*".
func Pointers() {
	s := []int{1}
	sort.Slice(&s, lessFn)
	p := &s
	sort.SliceStable(p, lessFn)
	ms := mySlice{1}
	sort.Slice(&ms, lessFn)
	sort.Slice((&s), lessFn)
	var po *other.Slice
	sort.Slice(po, lessFn)
}

// Pointers to anything else report without a fix.
func OtherPointers() {
	var a [3]int
	sort.Slice(&a, lessFn)
	i := 1
	sort.Slice(&i, lessFn)
	var pp **[]int
	sort.Slice(pp, lessFn)
}

func getSlice() []int        { return nil }
func getMySlice() mySlice    { return nil }
func getArg(n int) []int     { return nil }
func getTwo() ([]int, bool)  { return nil, false }
func getInt() int            { return 0 }
func (point) items() []point { return nil }
func (*point) pitems() []int { return nil }
func getPtrSlice() *[]int    { return nil }

// Nullary functions returning a slice get "()".
func Funcs() {
	sort.Slice(getSlice, lessFn)
	sort.Slice(getMySlice, lessFn)
	var pt point
	sort.Slice(pt.items, lessFn)
	sort.Slice((&pt).pitems, lessFn)
	var fv func() []string
	sort.Slice(fv, lessFn)
	sort.Slice(other.Names, lessFn)
	sort.Slice(func() []int { return nil }, lessFn)
}

// Other functions report without a fix.
func OtherFuncs() {
	sort.Slice(getArg, lessFn)
	sort.Slice(getTwo, lessFn)
	sort.Slice(getInt, lessFn)
	sort.Slice(getPtrSlice, lessFn)
	fs := getSlice
	pf := &fs
	sort.Slice(*pf, lessFn) // go/printer parenthesizes: (*pf)()
}

// Everything else reports without a fix.
func Others() {
	sort.Slice("abc", lessFn)
	sort.Slice(1.5, lessFn)
	sort.Slice(map[int]int{}, lessFn)
	sort.Slice(make(chan int), lessFn)
	sort.Slice(point{}, lessFn)
	sort.Slice(other.T{}, lessFn)
	sort.Slice(struct{ a int }{}, lessFn)
	sort.Slice(true, lessFn)
	var c complex128
	sort.Slice(c, lessFn)
}

// Not sort.Slice: a function value bound to it, and a local look-alike.
func NotCallee() {
	f := sort.Slice
	f(1, lessFn)
	Slice(1, lessFn)
	_ = sort.Ints
}

func Slice(x any, less func(i, j int) bool) {}
