//go:build ignore

package p

import "fmt"

func SumIgnored(xs []int, limit int) (int, error) {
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
