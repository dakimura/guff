// Package named mentions C in function bodies only, in the file that imports it.
package named

/*
static int one(void) { return 1; }
*/
import "C"

// One is 1.
func One() int {
	var n C.int = C.one()
	return int(n)
}
