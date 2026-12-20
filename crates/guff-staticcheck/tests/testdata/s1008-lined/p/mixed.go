package p

// MixedBefore: before any directive, reported.
func MixedBefore(x int) bool {
	if x != 5 {
		return true
	}
	return false
}

//line gen.go:200
func MixedIntoGen(x int) bool {
	if x < 6 {
		return true
	}
	return false
}

//line mixed.y:10
func MixedIntoYacc(x int) bool {
	if x > 7 {
		return true
	}
	return false
}

//line plain.go:300
func MixedIntoPlain(x int) bool {
	if x >= 8 {
		return false
	}
	return true
}
