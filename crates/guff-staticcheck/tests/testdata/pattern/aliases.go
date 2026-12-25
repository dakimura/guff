// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package aliases

import (
	"errors"
	"fmt"
	"net/url"
	"sort"

	"example.com/rx/al"
)

type (
	PSS       = sort.StringSlice
	PP        = PSS
	G[T any]  = sort.IntSlice
	U         = url.URL
	Own       []string
	PU        = *url.URL
)

func f(s []string, i []int, u *U, pu PU, own Own) {
	s = PSS(s)
	s = PP(s)
	s = al.SS(s)
	i = G[int](i)
	i = al.GS[int](i)
	type L = sort.StringSlice
	s = L(s)
	type LL = al.IS
	i = LL(i)
	own = Own(s)
	s = Own(s)
	u.Query().Add("a", "b")
	pu.Query().Add("a", "b")
	_ = errors.New(((fmt.Sprintf(("%d"), (1)))))
	_ = errors.New(fmt.Sprintf("%d",
		1,
	))
	_, _, _ = s, i, own
}

func g() {
	const k = 7
	_ = 1 / 200000000000000000000
	_ = 9223372036854775807 / 9223372036854775808
	_ = -1 / 2
	_ = -3 / 2
	_ = 1 / 2 / 3
	_ = 5 / 3
	var _ float64 = 1 / 2
	_ = 1 / k
}
