// Package dotimp imports sort under another name and with a dot.
package dotimp

import (
	. "sort"
	srt "sort"
)

func F() {
	var a [2]int
	Slice(a, func(i, j int) bool { return false })
	srt.SliceStable(&a, func(i, j int) bool { return false })
	_ = Ints
}
