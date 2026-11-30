// Package two has two files; time-equal excludes b.go, so a.go is its only
// TypeCheck caller.
package two

import (
	"time"

	"example.com/tc/sub"
)

// A is silent upstream.
func A(t1 time.Time) bool { return t1 == sub.Now() }
