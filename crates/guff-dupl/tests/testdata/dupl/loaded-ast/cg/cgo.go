package cg

// #include <stdlib.h>
import "C"

import "fmt"

var _ = C.size_t(0)

func SumC(xs []int, limit int) (int, error) {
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

func SumD(xs []int, limit int) (int, error) {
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
