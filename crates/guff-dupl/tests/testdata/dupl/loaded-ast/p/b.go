// Package p: the second file of the pass sits at a non-zero base
// in the shared FileSet.
package p

import "fmt"

var _ = 1

func SumB(xs []int, limit int) (int, error) {
	total := 0
	for i, x := range xs {
		if x < 0 {
			return 0, fmt.Errorf("negative value %d at %d", x, i)
		}
		if total+x > limit {
			total = limit
			break
		}
		total += x * 2
	}
	return total, nil
}
