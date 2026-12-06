package modesc

import t "ti\x6de"

const lim = 10

func f() {
	for i := t.Duration(0); i < lim; i++ {
		_ = i
	}
}
