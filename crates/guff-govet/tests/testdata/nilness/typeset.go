// Package typeset pins x/tools v0.53's nilness, which reads the type set
// (typeparams.TypeSetOf) instead of the core type in two places: the
// IndexAddr switch (a type parameter mixing *array and slice terms, or
// *arrays of different underlying types) and isNillable after a failed
// comma-ok assertion (interfaces, nillable type parameters, a named
// constraint, and the unrestricted / comparable / method-only constraints
// that stay silent). Measured against golangci-lint 2.16.0.
package typeset

import "io"

type myArray [4]int
type mySlice []int
type I interface{ M() }
type NamedU interface{ *int | []int }

func idxSliceNamed[P mySlice | []int](p P) int {
	if p == nil {
		return p[0]
	}
	return 0
}

func idxPtrsTilde[P ~*[4]int](p P) int {
	if p == nil {
		return p[0]
	}
	return 0
}

func idxMixedTilde[P ~*[4]int | ~[]int](p P) int {
	if p == nil {
		return p[0]
	}
	return 0
}

func idxMap[P ~map[int]int](p P) int {
	return p[0]
}

func assertNamedIface(x any) {
	if v, ok := x.(I); !ok {
		if v != nil {
			print()
		}
	}
}

func assertReader(x any) {
	if v, ok := x.(io.Reader); !ok {
		v.Read(nil)
	}
}

func assertMixed[P *int | int](x any) {
	if p, ok := x.(P); !ok {
		print(p)
	}
}

func assertNamedConstraint[P NamedU](x any) {
	if p, ok := x.(P); !ok {
		if p == nil {
			print()
		}
	}
}

func assertFuncChanMap[P func() | chan int | map[int]int](x any) {
	if p, ok := x.(P); !ok {
		if p != nil {
			print()
		}
	}
}

func assertComparable[P comparable](x any) {
	if p, ok := x.(P); !ok {
		print(p)
	}
}

func assertMethodConstraint[P interface{ M() }](x any) {
	if p, ok := x.(P); !ok {
		print(p)
	}
}

func assertNamedSlice(x any) {
	if v, ok := x.(mySlice); !ok {
		if v != nil {
			print()
		}
	}
}

func assertArray(x any) {
	if v, ok := x.(myArray); !ok {
		print(v[0])
	}
}

// An embedded comparable does not filter x/tools' term set (TypeSetOf
// ignores it), unlike the go/types type set.

type S struct{ f []int }

func idx[P interface {
	comparable
	*[4]int | []int
}](p P) int {
	if p == nil {
		return p[0]
	}
	return 0
}

func asrt[P interface {
	comparable
	*int | S
}](x any) {
	if v, ok := x.(P); !ok {
		if v != nil {
			print()
		}
	}
}

func asrt2[P interface {
	comparable
	*int | []int
}](x any) {
	if v, ok := x.(P); !ok {
		if v != nil {
			print()
		}
	}
}

type Ptrs interface{ *[4]int | *[2]int }

func embedNamed[P interface {
	Ptrs
	comparable
}](p P) int {
	if p == nil {
		return p[0]
	}
	return 0
}

func unionOfIfaces[P interface{ Ptrs | []int }](p P) int {
	if p == nil {
		return p[0]
	}
	return 0
}

func asrtCmpIface[P interface {
	comparable
	*int | map[int]int
}](x any) {
	if v, ok := x.(P); !ok {
		if v != nil {
			print()
		}
	}
}
