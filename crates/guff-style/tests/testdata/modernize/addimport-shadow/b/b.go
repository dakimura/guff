package b

import (
	. "slices"
	"sort"
)

var _ = Max[[]int]

// dot import, member visible: empty prefix.
func dotVisible(s []int) {
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}

// dot import, member shadowed: a new import is added.
func dotShadowed(s []int) {
	Sort := 1
	_ = Sort
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}
