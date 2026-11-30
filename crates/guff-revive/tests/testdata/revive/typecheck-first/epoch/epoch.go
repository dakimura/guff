// Package epoch: epoch-naming is the only TypeCheck caller, and the import of
// sub fails.
package epoch

import "example.com/tc/sub"

// F is silent upstream.
func F() {
	x := sub.Now().Unix()
	_ = x
}
