// Package gen: the module import sits in a generated file, which revive drops
// before type-checking, so the check of use.go alone succeeds.
package gen

import "time"

// Same reports.
func Same(t1, t2 time.Time) bool { return t1 == t2 }
