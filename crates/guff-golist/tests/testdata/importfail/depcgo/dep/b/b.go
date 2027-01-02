// Package b is fine by itself.
package b

import "example.com/dep/a"

// N is a's number.
func N() int { return a.N() }
