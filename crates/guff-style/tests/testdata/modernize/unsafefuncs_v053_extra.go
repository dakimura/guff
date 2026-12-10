package extra

import (
	"math"
	"unsafe"
)

// Constant offsets (x/tools v0.53 unsafefuncs: not above math.MaxInt32).

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + math.MaxInt32)
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + math.MaxInt32 + 1)
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + 1<<40)
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(8))
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(1<<33))
}

const small uintptr = 16

const big = 1 << 31

const cf = 4.0

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + small)
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + big)
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(cf))
}

func _(p unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + unsafe.Sizeof(p))
}

// Offsets converted from a type parameter: the conversion goes when every
// term of the type set is an integer.

type ints interface {
	~int | ~int32
}

type myInt int

func _[T ~int | ~int64](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T ~int | ~float64](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T ~int](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T int](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T ints](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T interface {
	comparable
	~uint | ~uint16
}](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T myInt](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

func _[T ~float32 | ~float64](p unsafe.Pointer, n T) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n))
}

// Offsets converted from other types.

func _(p unsafe.Pointer, n uint8, m myInt, f float32) (unsafe.Pointer, unsafe.Pointer, unsafe.Pointer) {
	return unsafe.Pointer(uintptr(p) + uintptr(n)),
		unsafe.Pointer(uintptr(p) + uintptr(m)),
		unsafe.Pointer(uintptr(p) + uintptr(f))
}

// deleteConv keeps the parentheses where precedence needs them.

func _(p unsafe.Pointer, n, m int) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(n*m))
}

func _(p unsafe.Pointer, n int) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) + uintptr(-n))
}

func _(p, q unsafe.Pointer) bool {
	return unsafe.Pointer(uintptr(p)+8) == q
}

func _(p unsafe.Pointer, n int) unsafe.Pointer {
	return unsafe.Pointer(uintptr(p) /* off */ + uintptr(n))
}
