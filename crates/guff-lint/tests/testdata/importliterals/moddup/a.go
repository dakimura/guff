package moddup

import (
	a "time"
	b "time"
)

var _ = a.Second

const lim = 10

func f() {
	for i := b.Duration(0); i < lim; i++ {
		_ = i
	}
}
