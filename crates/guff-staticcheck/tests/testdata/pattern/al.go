// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package al

import "sort"

type (
	SS        = sort.StringSlice
	IS        = sort.IntSlice
	GS[T any] = sort.IntSlice
)

func V() sort.StringSlice { return nil }
