// Package p uses a C name its preamble does not declare.
package p

// static int one(void) { return 1; }
import "C"

// N is a number.
func N() int {
	return int(C.one()) + int(C.missing_zz())
}
