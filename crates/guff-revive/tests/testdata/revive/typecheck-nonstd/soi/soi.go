// Package soi tests string-of-int.
package soi

import "example.com/ns/sub"

// F does things.
func F() {
	_ = string(sub.N)
	x := sub.N
	_ = string(x)
	var y int = sub.N
	_ = string(y)
	z := y
	_ = string(z)
	_ = string(sub.Int())
	_ = string(int(sub.N))
	_ = string(sub.N + 1)
	var i = 3
	_ = string(i)
	w, v := sub.N, 3
	_ = string(w)
	_ = string(v)
}
