// Package epochcg: a lone epoch-naming call in a cgo package.
package epochcg

// int one(void) { return 1; }
import "C"

import "time"

// F would be reported if revive's check passed.
func F() int {
	x := time.Now().Unix()
	return int(x) + int(C.one())
}
