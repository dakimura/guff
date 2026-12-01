// Package iml tests inefficient-map-lookup.
package iml

import "example.com/ns/sub"

// F does things.
func F() int {
	n := 0
	for k := range sub.M {
		if k == "x" {
			n++
		}
	}
	m := sub.M
	for k := range m {
		if k == "y" {
			n++
		}
	}
	return n
}
