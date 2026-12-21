// Package cg is a cgo package: lll reads this original file, not the
// output of cmd/cgo, and measures its lines.
//
// The package clause sits on line 5, so the shift between this file and
// the cooked copy is not zero.
package cg

/*
#include <stdlib.h>
#include <string.h>

// a long preamble comment line that is well over the sixty character limit
static int add(int a, int b) { return a + b; }
*/
import "C"

import (
	"unsafe" // a long import line inside a block, longer than sixty chars
)

// Add calls C with a line that is long in the original source file too.
func Add(a, b int) int {
	return int(C.add(C.int(a), C.int(b))) + int(C.add(C.int(b), C.int(a)))
}

// Free is short here; cmd/cgo turns it into a pointer-check closure.
func Free(p unsafe.Pointer) {
	C.free(p)
}

// Len has more short C calls whose rewrites grow.
func Len(s string) int {
	cs := C.CString(s)
	defer C.free(unsafe.Pointer(cs))
	return int(C.strlen(cs))
}

//go:noinline a directive line that is long but skipped by the lll linter
func noinline() {}

var _ = "a long line after the cgo calls, longer than sixty characters"
