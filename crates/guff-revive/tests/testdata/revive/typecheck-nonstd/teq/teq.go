// Package teq tests time-equal.
package teq

import "example.com/ns/sub"

// F does things.
func F() bool {
	a := sub.Now()
	return sub.Now() == sub.T || a != sub.T
}
