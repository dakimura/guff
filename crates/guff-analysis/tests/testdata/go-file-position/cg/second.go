// Copyright 2020 The Authors

package p

// #include <stdlib.h>
import "C"

func C2(x int) int {
	p := C.malloc(C.size_t(x))
	C.free(p)
	// TODO: second file
	if x > 0 {
		if x > 1 {
			if x > 2 {
				if x > 3 {
					return 1
				}
			}
		}
	}
	return 0
}
