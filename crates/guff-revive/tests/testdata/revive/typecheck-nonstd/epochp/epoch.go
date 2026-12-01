// Package epochp tests epoch-naming.
package epochp

import "example.com/ns/sub"

// F does things.
func F() {
	a := sub.Now().Unix()
	now := sub.T
	b := now.Unix()
	c := sub.T.UnixMilli()
	_, _, _ = a, b, c
}
