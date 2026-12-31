package uses

// no: a _test.go file.
var testLit = func(xs []string) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	return s
}
