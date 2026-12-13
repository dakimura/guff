// Package lencap indexes with len/cap of arrays whose operand has a call or a
// receive in it: go/types leaves those non-constant, and go/ssa folds them to
// the array length while still evaluating the operand. x/tools v0.53 also
// folds type parameters whose terms are arrays (or pointers to arrays) of one
// length, even without a core type.
package lencap

type A [3]int
type PA *[3]int

func arr() [3]int  { return [3]int{} }
func parr() *[3]int { return nil }
func named() A      { return A{} }
func namedPtr() PA  { return nil }
func sl() []int     { return []int{1, 2, 3, 4} }
func str() string   { return "abcd" }

func LenCall() int {
	s := make([]int, 2)
	return s[len(arr())]
}

func CapCall() int {
	s := make([]int, 3)
	return s[cap(arr())]
}

func LenPtrCall() int {
	s := []int{1, 2}
	return s[len(parr())]
}

func CapPtrCall() int {
	s := []int{1, 2, 3}
	return s[cap(parr())]
}

func LenNamed() int {
	s := make([]int, 3)
	return s[len(named())]
}

func LenNamedPtr() int {
	s := make([]int, 3)
	return s[len(namedPtr())]
}

func LenRecv(c chan [3]int) int {
	s := make([]int, 3)
	return s[len(<-c)]
}

func MakeLen() int {
	s := make([]int, len(arr()))
	return s[3]
}

func MakeLenInBounds() int {
	s := make([]int, len(arr()))
	return s[2]
}

func SliceLen() int {
	s := make([]int, 2)
	return s[len(sl())]
}

func StrLen() int {
	s := make([]int, 2)
	return s[len(str())]
}

func TArr[T ~[3]int](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TCapArr[T ~[3]int](x T) int {
	s := make([]int, 3)
	return s[cap(x)]
}

func TPtr[T ~*[3]int](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TArrPtr[T ~[3]int | ~*[3]int](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TArrElem[T ~[3]int | ~[3]int8](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TNamed[T A | *A](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

type C interface{ ~[3]int | ~*[3]int }

func TNamedC[T C](x T) int {
	s := make([]int, 3)
	return s[cap(x)]
}

func TComp[T interface {
	comparable
	~[3]int
}](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TArrArr4[T ~[3]int | ~[4]int](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TArrSlice[T ~[3]int | ~[]int](x T) int {
	s := make([]int, 3)
	return s[len(x)]
}

func TCall[T ~[3]int](k func() T) int {
	s := make([]int, 3)
	return s[len(k())]
}

func TCallMix[T ~[3]int | ~*[3]int](k func() T) int {
	s := make([]int, 3)
	return s[cap(k())]
}

func TMakeMix[T ~[3]int | ~*[3]int](x T) int {
	s := make([]int, len(x))
	return s[3]
}
