// Package twocg: two cgo files, the one with the call excluded.
package twocg

// int three(void) { return 3; }
import "C"

// T calls C.
func T() int { return int(C.three()) }
