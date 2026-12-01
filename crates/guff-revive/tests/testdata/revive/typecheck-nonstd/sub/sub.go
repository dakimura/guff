// Package sub is imported by the others.
package sub

import "time"

// S is a string key type.
type S string

// K is an untyped constant.
const K = "k"

// N is an int.
var N = 65

// D is a duration.
var D = time.Second

// T is a time.
var T = time.Now()

// M is a map.
var M = map[string]int{}

// Now is time.Now.
func Now() time.Time { return time.Now() }

// Int returns an int.
func Int() int { return 1 }
