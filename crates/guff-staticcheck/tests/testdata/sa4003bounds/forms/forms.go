// Package forms spells the ends of a range in the ways that count as an integer
// literal or a constant of package math, and in the ways that do not.
package forms

import (
	"math"
	m "math"
)

const max = 255

const maxMath = math.MaxUint8

type limits struct{ MaxUint8 uint8 }

func literals(u8 uint8, i8 int8, u64 uint64) {
	_ = u8 > 0xff
	_ = u8 > 0b1111_1111
	_ = u8 > 0o377
	_ = u8 > 0377
	_ = u8 > 2_5_5
	_ = u8 > +255
	_ = u8 > (255)
	_ = u8 > ((+(255)))
	_ = i8 > - -127
	_ = i8 < -(128)
	_ = i8 < (-128)
	_ = u64 > 0xffff_ffff_ffff_ffff
}

func notLiterals(u8 uint8, i8 int8, u64 uint64) {
	_ = u8 > max
	_ = u8 > maxMath
	_ = u8 > 1<<8-1
	_ = u8 > 'ÿ'
	_ = u8 > 255.0
	_ = u8 > uint8(255)
	_ = u8 > ^uint8(0)
	_ = i8 < -math.MaxInt8-1
	_ = i8 < ^127
	_ = u64 > 1<<64-1
}

func selectors(u8 uint8, u uint, i int, i64 int64, l limits) {
	_ = u8 > m.MaxUint8
	_ = u8 > (math.MaxUint8)
	_ = u8 > l.MaxUint8
	_ = u8 > math.MaxInt8
	_ = u > math.MaxUint
	_ = i > math.MaxInt
	_ = i < math.MinInt
	_ = i64 > math.MaxInt
}

// The left operand names the type, whatever it is made of.
func operands(s []int, p *uint8, u16 uint16) {
	_ = uint8(u16) > 255
	_ = *p > 255
	_ = (*p) > 255
	_ = len(s) > math.MaxInt64
	_ = u16&0xff > 65535
	_ = u16>>8 > math.MaxUint16 || u16 < 0
	if 65535 >= u16 && u16 >= 65535 {
		return
	}
	for u16 <= 65535 {
		u16++
	}
}

// Silent: nothing here has a literal end next to an operand of its type.
func constants() {
	_ = 0 >= uint8(3)
	_ = math.MaxUint8 >= math.MaxUint8
}
