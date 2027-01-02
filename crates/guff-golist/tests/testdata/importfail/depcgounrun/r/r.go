// Package r fails in cgo, which never runs: a dependency does not compile.
package r

// static int one(void) { return 1; }
import "C"

import "example.com/dep/b"

// R is a number.
func R() int { return b.N() + int(C.missing_zz()) }
