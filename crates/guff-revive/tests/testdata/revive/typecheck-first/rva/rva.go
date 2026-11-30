// range-val-address returns before TypeCheck from go 1.22 on (go.mod says
// 1.24), so time-equal is the only caller.
package rva

import (
	"time"

	"example.com/tc/sub"
)

// Same is silent upstream.
func Same(ts []time.Time) bool {
	for _, t := range ts {
		_ = &t
		return t == sub.Now()
	}
	return false
}
