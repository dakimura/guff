// Package b is fine by itself, cgo included.
package b

// static int one(void) { return 1; }
import "C"

import "example.com/dep/a"

// N is a number.
func N() int { return a.N() + int(C.one()) }
