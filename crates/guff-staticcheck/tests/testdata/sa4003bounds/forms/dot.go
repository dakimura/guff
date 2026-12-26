package forms

import . "math"

func dot(u8 uint8, i8 int8) {
	_ = u8 > MaxUint8
	_ = i8 < MinInt8
}
