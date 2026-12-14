package a

import (
	"slices"
	"sort"
	sl "slices"
)

var _ = slices.Max[[]int]
var _ = sl.Min[[]int]

// existing import shadowed by a local: fresh name slices0.
func localShadow(s []int) {
	slices := 1
	_ = slices
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}

// existing import and slices0 both shadowed: slices1.
func twoShadows(s []int, slices0 int) {
	slices := 1
	_, _ = slices, slices0
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}

// parameter shadows the import name.
func paramShadow(s []int, slices string) {
	_ = slices
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}

// shadowed in an enclosing block, not the innermost.
func outerBlock(s []int) {
	slices := 0
	_ = slices
	if len(s) > 0 {
		for range 1 {
			sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
		}
	}
}

// shadowed after the fix site: the import is still visible.
func shadowAfter(s []int) {
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
	slices := 0
	_ = slices
}

// both names shadowed: the alias sl is not usable either.
func bothShadowed(s []int) {
	slices, sl := 0, 0
	_, _ = slices, sl
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}

// plain: reuse the first matching import.
func plain(s []int) {
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}
