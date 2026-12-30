package noreturn

// Self-contained: the unit test type-checks this file alone.

type outOfRange struct{}

func (outOfRange) abort() { panic("out of range") }

func abort() { outOfRange{}.abort() }

func mayAbort(x int) {
	if x < 0 {
		abort()
	}
}

func localAborts(x int) uint8 {
	if x < 0 || x > 255 {
		abort()
	}
	return uint8(x)
}

func localMayAbort(x int) uint8 {
	if x < 0 || x > 255 {
		mayAbort(x)
	}
	return uint8(x) // want
}

func localDefers(x int) uint8 {
	if x < 0 || x > 255 {
		defer abort()
	}
	return uint8(x) // want
}

func localDead(x int) uint8 {
	abort()
	return uint8(x)
}
