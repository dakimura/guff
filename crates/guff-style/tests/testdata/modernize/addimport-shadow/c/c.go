package c

import "sort"

// no import of slices, local named slices: renaming import.
func noImport(s []int) {
	slices := 1
	_ = slices
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}

func noImport2(s []int) {
	sort.Slice(s, func(i, j int) bool { return s[i] < s[j] })
}
