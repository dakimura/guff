// Package slicetoarray pins nilness's `conversionpanic` and the
// SliceToArrayPointer arm of nilnessOf (x/tools v0.52.0). One function per
// shape of go/ssa's emitConv slice classification: to an array pointer, to an
// array (a SliceToArrayPointer the conversion leaves without a position, then
// a load), to a zero-length array or array pointer, through a named array
// type, from a nil constant (not folded: the conversion may panic), and from a
// type parameter whose terms are all slices.
//
// Not here: a named pointer type (`type P *[5]int; P(s)`) or a type-parameter
// destination. Upstream's slice2ArrayPtrLen type-asserts `*types.Pointer` /
// `*types.Array` and panics on both, failing the whole govet run.
package slicetoarray

type A5 [5]int

func ptrNil(s []int) int {
	if s == nil {
		p := (*[1]int)(s) // conversionpanic
		return p[0]       // no "nil dereference": nilnessOf answers unknown
	}
	return 0
}

func derefNil(s []int) int {
	if s == nil {
		return (*(*[1]int)(s))[0] // conversionpanic
	}
	return 0
}

func arrNil(s []int) int {
	if s == nil {
		a := [1]int(s) // the SliceToArrayPointer has no position: nothing
		return a[0]
	}
	return 0
}

func namedArrNil(s []int) A5 {
	if s == nil {
		return A5(s) // nothing, as arrNil
	}
	return A5{}
}

func namedElemPtrNil(s []int) *A5 {
	if s == nil {
		return (*A5)(s) // conversionpanic
	}
	return nil
}

func ptrZeroNil(s []int) *[0]int {
	if s == nil {
		return (*[0]int)(s) // len 0: no panic
	}
	return nil
}

func arrZeroNil(s []int) [0]int {
	if s == nil {
		return [0]int(s) // the zero constant
	}
	return [0]int{}
}

func constNilPtr() *[2]int {
	return (*[2]int)([]int(nil)) // conversionpanic
}

func constNilArr() [2]int {
	return [2]int([]int(nil)) // no position: nothing
}

func constNilZero() *[0]int {
	return (*[0]int)([]int(nil)) // folded to nil
}

func nonNilAfter(s []int) int {
	p := (*[3]int)(s)
	if p == nil { // impossible: a non-empty array pointer is non-nil
		return 1
	}
	return p[0]
}

func zeroFollowsSlice(s []int) bool {
	if s != nil {
		return false
	}
	p := (*[0]int)(s)
	return p == nil // the slice's nilness, but not a block condition: nothing
}

func zeroFollowsSliceIf(s []int) int {
	if s != nil {
		return 0
	}
	p := (*[0]int)(s)
	if p == nil { // tautological iff the zero-length arm returns the slice's nilness
		return 1
	}
	return 2
}

func paren(s []int) int {
	if s == nil {
		p := ((*[2]int))(s) // conversionpanic
		return p[1]
	}
	return 0
}

func srcParam[S ~[]int](s S) int {
	if s == nil {
		p := (*[1]int)(s) // conversionpanic
		return p[0]
	}
	return 0
}

func srcParamArr[S ~[]int](s S) int {
	if s == nil {
		a := [1]int(s) // nothing, as arrNil
		return a[0]
	}
	return 0
}
