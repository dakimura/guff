// Package slicetoarray pins purity (SA4017) across slice-to-array
// conversions. honnef's IR builds `[N]T(s)` as one SliceToArray instruction,
// which purity does not look at; go/ssa (and guff-ssa) build a
// SliceToArrayPointer and a load, and a load of a non-stack address makes a
// function impure. An explicit `*(*[N]T)(s)` is a real load in both IRs.
package slicetoarray

func pureArr(n int) [2]int {
	s := make([]int, n)
	return [2]int(s)
}

func pureNamedArr(n int) A2 {
	s := make([]int, n)
	return A2(s)
}

type A2 [2]int

func impureDeref(n int) [2]int {
	s := make([]int, n)
	return *(*[2]int)(s)
}

func purePtrLen(n int) int {
	s := make([]int, n)
	return len((*[2]int)(s))
}

func pureZero(n int) [0]int {
	s := make([]int, n)
	return [0]int(s)
}

func pureIndex(n int) int {
	s := make([]int, n)
	return [3]int(s)[1]
}

func Use() {
	pureArr(1)
	pureNamedArr(1)
	impureDeref(1)
	purePtrLen(1)
	pureZero(1)
	pureIndex(1)
}
