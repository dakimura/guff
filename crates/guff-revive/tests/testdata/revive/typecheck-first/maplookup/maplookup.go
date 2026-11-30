// Package maplookup: inefficient-map-lookup is the only TypeCheck caller, and the
// import of sub fails.
package maplookup

import "example.com/tc/sub"

// F is silent upstream.
func F(m map[string]int) bool {
	_ = sub.Now
	for k := range m {
		if k == "target" {
			return true
		}
	}
	return false
}
