// Package typeparams asks the same of type parameters: 0 wants every term
// unsigned, the bounds want a single underlying type.
package typeparams

import "math"

type MyUint8 uint8

type Unsigned interface {
	~uint | ~uint8 | ~uint16 | ~uint32 | ~uint64 | ~uintptr
}

func tilde[T ~uint8](v T) {
	_ = v < 0
	_ = v >= 0
	_ = v > 255
	_ = v <= math.MaxUint8
	_ = 255 >= v
}

func same[T uint8 | MyUint8](v T) {
	_ = v < 0
	_ = v > 255
	_ = v >= math.MaxUint8
}

func mixed[T uint8 | uint16](v T) {
	_ = v < 0
	_ = v >= 0
	_ = 0 > v
	_ = 0 <= v
	_ = v > 255
	_ = v <= 255
}

func all[T Unsigned](v T) bool { return v >= 0 }

func signed[T ~int8](v T) {
	_ = v < 0
	_ = v < -128
	_ = v >= math.MinInt8
	_ = v > 127
}

func both[T int | uint](v T) {
	_ = v < 0
	_ = v >= 0
}

func withString[T ~uint8 | ~string](v, w T) { _ = v < w }

func method[T interface {
	~uint16
	String() string
}](v T) {
	_ = v >= 0
	_ = v > 65535
}

func slices[E ~uint8, S ~[]E](s S) {
	_ = s[0] > 255
	_ = s[0] < 0
}

func eq[T comparable](v T, w T) { _ = v == w }

type box[T ~uint32] struct{ v T }

func (b box[T]) full() bool { return b.v >= math.MaxUint32 }

type alias = uint8

type alias2[T any] = MyUint8

func aliases(a alias, b alias2[int]) {
	_ = a > 255
	_ = b > 255
	_ = b < 0
}
