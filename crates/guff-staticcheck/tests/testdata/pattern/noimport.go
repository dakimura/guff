// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package noimport

import "example.com/rx/al"

func f(s []string, i []int) {
	s = al.SS(s)
	i = al.IS(i)
	i = al.GS[int](i)
	_, _ = s, i
}
