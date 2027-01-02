// Package shadow compares with the constants of another package called math.
package shadow

import "example.com/sa4003bounds/shadow/math"

func f(u8 uint8) {
	_ = u8 > math.MaxUint8
	_ = u8 > 255
}
