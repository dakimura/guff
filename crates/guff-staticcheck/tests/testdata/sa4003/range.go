package main

// The ends of a range as literals, which need no import. The highest uint64
// does not fit an int64, so the value cannot be compared as one.
func ends(u8 uint8, u64 uint64, i8 int8) {
	_ = u8 > 255
	_ = 255 >= u8
	_ = u64 >= 18446744073709551615
	_ = i8 < -128
	_ = i8 >= -128
}

func inside(u8 uint8, u64 uint64, i8 int8, p uintptr) {
	_ = u8 < 255
	_ = u8 > 254
	_ = u8 > 1<<8-1
	_ = u64 > 9223372036854775807
	_ = i8 > -128
	_ = i8 < 0
	_ = p > 18446744073709551615
}

// 0 wants every term unsigned, the ends want one underlying type.
func one[T ~uint8](v T) {
	_ = v < 0
	_ = v > 255
}

func several[T uint8 | uint16](v T) {
	_ = v < 0
	_ = v > 255
}

func signs[T uint | int](v T) { _ = v < 0 }
