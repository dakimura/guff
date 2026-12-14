package e

import (
	"slices"
	"sort"
)

var _ = slices.Max[[]int]

// slices and slices0 both taken at the fix site: fresh name slices1.
func twoTaken(s []int, slices0 int) {
	slices := 1
	_, _ = slices, slices0
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}
