package r

import (
	"example.com/dep/c"

	"example.com/dep/b"
)

// G calls both.
func G() { c.K(); b.H() }
