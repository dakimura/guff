package p

// Every loop in a file is a loop of its own, wherever it stands: these are the
// positions a walk that finds loops one at a time can miss or visit twice.

var pkgFunc = func(words []string) string {
	s := ""
	for _, w := range words {
		s += w
	}
	return s
}

// Three deep: every level reports.
func threeDeep(rows [][][]string) string {
	s := ""
	for _, a := range rows {
		s += "["
		for _, b := range a {
			s += "("
			for i := 0; i < len(b); i++ {
				s += b[i]
			}
		}
	}
	return s
}

// Only the innermost loop concatenates, and a sibling follows it.
func innerOnly(rows [][]string) (string, int) {
	s, n := "", 0
	for _, r := range rows {
		n += len(r)
		for _, c := range r {
			s += c
		}
		for range r {
			s += "|"
		}
	}
	return s, n
}

// The outer loop declares the string, so only the inner one reports.
func outerLocal(rows [][]string) []string {
	var out []string
	for _, r := range rows {
		line := ""
		for _, c := range r {
			line += c
		}
		out = append(out, line)
	}
	return out
}

// A loop in a function literal, itself inside a loop.
func literal(rows [][]string) []func() string {
	var fs []func() string
	for _, r := range rows {
		fs = append(fs, func() string {
			s := ""
			for _, c := range r {
				s += c
			}
			return s
		})
	}
	return fs
}

// A loop the outer loop's own walk never enters, under a switch and a label.
func underSwitch(rows [][]string, k int) string {
	s := ""
	for _, r := range rows {
		switch k {
		case 1:
		next:
			for _, c := range r {
				if c == "" {
					continue next
				}
				s += c
			}
		}
	}
	return s
}
