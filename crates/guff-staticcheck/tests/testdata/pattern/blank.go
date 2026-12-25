// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package blank

import "example.com/rx/al"

func f(s []string) {
	s = al.SS(s)
	_ = al.V().Len()
	_ = s
}
