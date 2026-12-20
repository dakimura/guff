package groups

// A cgo file: the pass sees the cooked file, whose //line directives map
// every comment back to this one. Ends with in
// in the doc of the preamble group.

/*
int twice(int x) { return x + x; } // the the preamble
*/
import "C"

// Twice calls calls into C.
func Twice(x int) int {
	// ends with by
	// by the cooked body
	return int(C.twice(C.int(x))) // trailing trailing
}
