package c

import "sort"

var slices = 1

// package-level object named slices: fresh name.
func pkgLevel(s []int) {
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}
