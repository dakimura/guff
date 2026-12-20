// Package splitcg: the cgo file is excluded from epoch-naming.
package splitcg

// int two(void) { return 2; }
import "C"

// G calls C.
func G() int { return int(C.two()) }
