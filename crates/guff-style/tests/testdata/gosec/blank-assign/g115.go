package dbg

func helper() {}

type T struct{ n int }

func used(x any) {}

// An `if` whose body emits nothing: the block goes, and with it the edge that
// no range check guards.
func funcToBlank(x uint32, ok bool) uint8 {
	if x < 10 {
		if ok {
			_ = helper
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func varToBlank(x uint32, ok bool) uint8 {
	if x < 10 {
		if ok {
			_ = x
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func constToBlank(x uint32, ok bool) uint8 {
	if x < 10 {
		if ok {
			_ = 1
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func emptyBody(x uint32, ok bool) uint8 {
	if x < 10 {
		if ok {
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func elseToBlank(x uint32, ok bool) uint8 {
	if x < 10 {
		if ok {
			used(1)
		} else {
			_ = helper
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func forBody(x uint32, n int) uint8 {
	if x < 10 {
		for i := 0; i < n; i++ {
			_ = helper
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func switchBody(x uint32, k int) uint8 {
	if x < 10 {
		switch k {
		case 1:
			_ = helper
		case 2:
			_ = k
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}

func assignInside(x uint32, ok bool) uint8 {
	y := 0
	if x < 10 {
		if ok {
			y = 1
		}
	} else if x >= 200 {
		return 0
	}
	used(y)
	return uint8(x)
}

func addrToBlank(x uint32, ok bool) uint8 {
	var t T
	if x < 10 {
		if ok {
			_ = &t
		}
	} else if x >= 200 {
		return 0
	}
	return uint8(x)
}
