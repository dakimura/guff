package unusedorder

import (
	"structs"
	"unsafe"
)

// What is met before its declaration comes first on its line. Assigning to a
// plain variable does not meet it; everything read on the way does.

func Set(xs []int, c chan int) {
	wAssign = 1
	wOp += 1
	wInc++
	(wParen) = 1
	for wKey = range xs {
	}
	for _, wValue = range xs {
	}
	select {
	case wComm = <-c:
	}
}

var bAssign, wAssign int
var bOp, wOp int
var bInc, wInc int
var bParen, wParen int
var bKey, wKey int
var bValue, wValue int
var bComm, wComm int

func deadWrites(xs []int) {
	rIndexed[0] = 1
	xs[rIndex] = 1
	*rStar = 1
	rStruct.N = 1
	wBoth = rBoth
}

var bIndexed, rIndexed []int
var bIndex, rIndex int
var bStar, rStar *int
var bStruct, rStruct struct{ N int }
var bBoth, wBoth, rBoth int

// Fields met in a function that is unused itself.
func deadFields(f fields, xs []int) {
	_ = f.fRead
	f.fWrite = 1
	(f.fInc)++
	for f.fRange = range xs {
	}
	_ = fields{fKeyed: 1}
}

type fields struct {
	bRead, fRead   int
	bWrite, fWrite int
	bInc, fInc     int
	bRange, fRange int
	bKeyed, fKeyed int
}

// A literal without keys names every field, before its values; an element
// `{1}` of a slice of pointers does not.
func deadLiterals() {
	_ = plain{rValue}
	_ = []*pointed{{1}}
	_ = generic[int]{1}
}

type besidePlain struct{ q int }; type plain struct{ v int }; var rValue int
type besidePointed struct{ q int }; type pointed struct{ v int }
type besideGeneric struct{ q int }; type generic[P any] struct{ v int }

// A promoted name is met before the embedded fields it goes through.
func deadPromoted(o outer) { _ = o.deep }

func deadPromotedKey() { _ = keyed{under: rKey} }

type besideOuter struct{ q int }; type outer struct{ middle }; type middle struct{ inner }; type inner struct{ deep int }
type below struct{ under int }
type besideKeyed struct{ q int }; type keyed struct{ below }; var rKey int

// Conversions meet the fields of both sides.
func deadConversions(f from, p *pinned) {
	_ = to(f)
	_ = unsafe.Pointer(p)
}

type besideTo struct{ q int }; type from struct{ v int }; type to struct{ v int }
type besidePinned struct{ q int }; type part struct{ v int }; type pinned struct{ parts [2]part }

func UseFields(fields, plain, pointed, generic[int], outer, middle, inner, below, keyed, from, to, part, pinned) {}
func UseBeside(besidePlain, besidePointed, besideGeneric, besideOuter, besideKeyed, besideTo, besidePinned) {}

// An embedded field's type argument is met before its type.
type embedsOne struct{ one[argOne] }

type one[P any] struct{}; type argOne int

// With two of them the arguments are not met at all.
type embedsTwo struct{ two[argTwo, argTwo] }

type argTwo int; type two[P, Q any] struct{}

// A literal of a type parameter, and a conversion to one, is one of the struct
// its constraint names.
func deadParam[T coreLit]() { _ = T{1} }

func deadParamConversion[T coreTo](x coreFrom) { _ = T(x) }

type besideCoreLit struct{ q int }; type coreLit struct{ v int }
type besideCoreTo struct{ q int }; type coreFrom struct{ v int }; type coreTo struct{ v int }

// `structs.HostLayout` uses the fields below it too, a pointer to it nothing.
type deadLayout struct { _ structs.HostLayout; p laidOut }

type besideLaidOut struct{ q int }; type laidOut struct{ v int }

type pointsToLayout struct {
	_ *structs.HostLayout
	p notLaidOut
}

type besideNotLaidOut struct{ q int }; type notLaidOut struct{ v int }

func UseMore(besideCoreLit, coreLit, besideCoreTo, coreFrom, coreTo, besideLaidOut, laidOut, pointsToLayout, besideNotLaidOut, notLaidOut) {}
