package a

func f(a, b bool) int {
	if a ||
		b {

		return 1
	} else {

		return 2
	}
	if a {

		return 1
	} else {

		return 2
	}
	if a ||
		b {

		return 1
	} else if b {

		return 2
	} else {

		return 3
	}
}
