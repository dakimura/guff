package splitcg

import "time"

// H uses a time.
func H() int64 {
	x := time.Now().Unix()
	return x
}
