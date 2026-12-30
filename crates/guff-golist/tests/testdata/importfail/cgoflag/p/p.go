// Package p asks for a compiler flag cmd/go does not allow.
package p

// #cgo CFLAGS: -fplugin=zz.so
// static int one(void) { return 1; }
import "C"

// N is a number.
func N() int {

	return int(C.one())
}
