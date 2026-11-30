// Package gen2: use.go refers to a name only the generated file declares.
package gen2

import "time"

// Same: revive's check of use.go alone does not know Zero.
func Same(t1 time.Time) bool { return t1 == Zero && t1 == time.Time{} }
