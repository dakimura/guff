// Package tnm tests time-naming.
package tnm

import (
	"time"

	"example.com/ns/sub"
)

var fooSecs = sub.D
var barSecs time.Duration = sub.D
var bazSecs = time.Second
var quxMs = 2 * sub.D
var quuxMs = time.Duration(sub.N)

// F does things.
func F() {
	var aSecs = sub.D
	var bSecs time.Duration
	_, _ = aSecs, bSecs
}
