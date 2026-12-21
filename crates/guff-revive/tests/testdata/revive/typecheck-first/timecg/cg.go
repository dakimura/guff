// Package timecg: time-equal in a cgo package.
package timecg

import "C"

import "time"

// Same compares.
func Same(t1, t2 time.Time) bool {
	return t1 == t2
}
