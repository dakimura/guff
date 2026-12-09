package p

import (
	"cmp"
	"fmt"
)

type Integer interface {
	~int | ~int8 | ~int16 | ~int32 | ~int64
}

type Float interface{ ~float32 | ~float64 }

type Nested interface{ Integer }

type OnlyInt interface{ ~int }

type F float64

type MyInt int

func mixedInts[T ~int | ~int64](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func nopeMixedFloat[T ~int | ~float64](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func single[T ~int](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func singleExact[T int](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func singleFloat[T ~float64](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func namedSingle[T OnlyInt](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func nested[T Nested](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func ordered[T cmp.Ordered](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func floats[T Float](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func myint[T MyInt](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func ifelseMixed[T ~int | ~int64](a, b T) T {
	var x T
	if a < b {
		x = a
	} else {
		x = b
	}
	return x
}

func ifelseSingle[T ~int](a, b T) T {
	var x T
	if a < b {
		x = a
	} else {
		x = b
	}
	return x
}

func ifelseFloat[T ~int | ~float64](a, b T) T {
	var x T
	if a < b {
		x = a
	} else {
		x = b
	}
	return x
}

func ifelseAny(a, b int) {
	var x any
	if a < b {
		x = a
	} else {
		x = b
	}
	fmt.Println(x)
}

func ifelseStringer(a, b MyS) {
	var x fmt.Stringer
	if a < b {
		x = a
	} else {
		x = b
	}
	fmt.Println(x)
}

type MyS string

func (MyS) String() string { return "" }

func ifelseInt(a, b int) int {
	var x int
	if a < b {
		x = a
	} else {
		x = b
	}
	return x
}

func ifelseNamedFloat(a, b F) F {
	var x F
	if a < b {
		x = a
	} else {
		x = b
	}
	return x
}

func pattern2Float(a, b float64) float64 {
	x := a
	if b < x {
		x = b
	}
	return x
}

func pattern2Any(a, b int) any {
	var x any = 0
	_ = x
	x = a
	if b < a {
		x = b
	}
	return x
}

func blank(a, b int) {
	if a < b {
		_ = a
	} else {
		_ = b
	}
}

func sliceElem(s []int, a, b int) {
	if a < b {
		s[0] = a
	} else {
		s[0] = b
	}
}

func ptrDeref(p *float64, a, b float64) {
	if a < b {
		*p = a
	} else {
		*p = b
	}
}

type R rune

type B byte

func runeTerms[T R | int32](a, b T) T {
	x := a
	if b < x {
		x = b
	}
	return x
}

func byteTerms[T B | uint8](a, b T) T {
	var x T
	if a < b {
		x = a
	} else {
		x = b
	}
	return x
}
