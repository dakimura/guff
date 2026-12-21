package lines

// TODO: before the directive
func D(x int) int {
	if x > 0 {
		if x > 1 {
			return 1
		}
	}
//line mid.go:5
	// FIXME: after the directive
	if x > 0 {
		if x > 1 {
			if x > 2 {
				return 1
			}
		}
	}
	return 0
}

//line elsewhere.txt:3
// BUG: in a .txt region
func E(x int) int {
	if x > 0 {
		if x > 1 {
			if x > 2 {
				return 1
			}
		}
	}
	return 0
}
