package shift

import "unsafe"

const (
	wordBits = 8 * unsafe.Sizeof(int(0))
	yes      = true
	no       = false
)

type flag bool

func ifs(x int8, b bool) {
	if false {
		_ = x << 8
	}
	if false {
		_ = x << 8
	} else {
		_ = x << 9 // want
	}
	if true {
		_ = x << 8 // want
	} else {
		_ = x << 9
	}
	if b {
		_ = x << 8 // want
	} else if no {
		_ = x << 9
	} else if yes {
		x <<= 10 // want
	} else if b {
		_ = x << 11
	} else {
		x <<= 12
	}
	if wordBits == 32 {
		if b {
			for range 3 {
				func() { x >>= 8 }()
			}
		}
	}
	if flag(false) {
		_ = x << 8
	}
	if b && false {
		_ = x << 8 // want
	}
	if y := x << 8; false { // want
		_ = y << 9
	}
	if x<<8 == 0 { // want
		_ = x
	}
	if false { _ = x << 8 }; _ = x << 9 // want
	if true { _ = x << 8 } else { _ = x << 9 } // want
}

func tagless(x int8, b bool) {
	switch {
	case false:
		_ = x << 8
	case no, 1 > 2:
		_ = x << 9
	case false, b:
		_ = x << 10 // want
	case true:
		_ = x << 11 // want
	case false, true:
		_ = x << 12 // want
	default:
		_ = x << 13 // want
	}
	switch y := x << 8; { // want
	case false:
		_ = y << 9
	}
	switch {
	case false: _ = x << 8; case b: _ = x << 9 // want
	}
}

func tagged(x int8, n int, e any) {
	switch 1 {
	case 2:
		_ = x << 8
	case 3, 4:
		_ = x << 9
	case 1:
		_ = x << 10 // want
	case 5, n:
		_ = x << 11 // want
	case -1:
		_ = x << 12 // want
	case 6, -2:
		_ = x << 13 // want
	default:
		_ = x << 14 // want
	}
	switch 'a' {
	case 'b':
		_ = x << 8
	case 'a':
		_ = x << 9 // want
	}
	switch -1 {
	case 2:
		_ = x << 8 // want
	}
	switch n {
	case 2:
		_ = x << 8 // want
	}
	switch true {
	case false:
		_ = x << 8 // want
	}
	switch "a" {
	case "b":
		_ = x << 8 // want
	}
	switch 1.0 {
	case 2:
		_ = x << 8 // want
	}
	switch wordBits {
	case 32:
		_ = x << 8
	case 64:
		_ = x << 9 // want
	}
	switch e.(type) {
	case int:
		_ = x << 8 // want
	}
	for false {
		_ = x << 8 // want
	}
}
