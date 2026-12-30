// Package r imports, through b, a package cgo fails on.
package r

import "example.com/dep/b"

// R is b's number.
func R() int { return b.N() }
