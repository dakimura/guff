package r

import (
	"example.com/dep/b"
	"example.com/dep/c"
)

func G() int {
	c.C()
	return b.H()
}
