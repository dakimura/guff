// Package gencg: the cgo file is generated, so revive leaves it out.
package gencg

import "time"

// F uses a time.
func F() int64 {
	x := time.Now().Unix()
	return x + int64(One())
}
