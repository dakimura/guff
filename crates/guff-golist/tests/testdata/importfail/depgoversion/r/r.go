package r

import "example.com/dep/b"

func G() int {
	return b.H()
}
