package modbt

import t `time`

const lim = 10

func f() {
	for i := t.Duration(0); i < lim; i++ {
		_ = i
	}
}
