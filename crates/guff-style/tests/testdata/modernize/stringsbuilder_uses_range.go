// Package rangeuses holds the shapes whose upstream fix does not compile:
// a string.Builder where the statement needs an assignable string.
package rangeuses

// want: the key of a range counts as a read.
func RangeKey(xs []string, m map[string]int) {
	s := ""
	for _, x := range xs {
		s += x
	}
	for s = range m {
	}
}

// want: so does the value.
func RangeValue(xs []string) {
	s := ""
	for _, x := range xs {
		s += x
	}
	for _, s = range xs {
	}
}

// no: a += follows the read in the header.
func RangeKeyThenAssign(xs []string, m map[string]int) {
	s := ""
	for s = range m {
		s += "x"
	}
	_ = s
}

// want: the receive of a comm clause is a statement of the clause.
func CommDecl(xs []string, c chan string) {
	select {
	case s := <-c:
		for _, x := range xs {
			s += x
		}
		_ = s
	}
}
