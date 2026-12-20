// Package mapcg: inefficient-map-lookup in a cgo package.
package mapcg

import "C"

// F loops.
func F(m map[string]int) bool {
	for k := range m {
		if k == "target" {
			return true
		}
	}
	return false
}
