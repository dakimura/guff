// Package wrap calls sort.Slice for its callers; it imports sort itself.
package wrap

import "sort"

func Sort(x any) {
	sort.Slice(x, func(i, j int) bool { return false })
}

// Fn hands out sort.Slice as a value.
var Fn = sort.Slice
