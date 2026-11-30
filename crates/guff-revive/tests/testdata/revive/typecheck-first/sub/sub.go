// Package sub imports the standard library only: revive's type check passes.
package sub

import "time"

// Now is time.Now.
func Now() time.Time { return time.Now() }

// Same compares two times (time-equal reports: the check succeeded).
func Same(t1, t2 time.Time) bool {
	return t1 == t2
}
