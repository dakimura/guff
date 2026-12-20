package twocg

// #include <stdlib.h>
import "C"

import "time"

// U uses a time.
func U() int64 {
	x := time.Now().Unix()
	return x
}
