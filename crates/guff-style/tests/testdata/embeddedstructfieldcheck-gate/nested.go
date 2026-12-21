package p

import "sync"

type Base struct{ N int }

// The only embedded fields in this file are inside a function and a
// composite literal type, never at top level.
func nested() {
	type local struct {
		Base
		X int
	}
	_ = local{}
	_ = []struct {
		W int
		*Base
	}{}
}

var v = struct {
	sync.Mutex
	// Doc comment on the first regular field.
	Count int
}{}
