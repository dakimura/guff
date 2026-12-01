package importcomment /* x */ // import "example.com/two"

// Two comments in one group on the package line: not reported (len(c.List) != 1).
func two() {}
