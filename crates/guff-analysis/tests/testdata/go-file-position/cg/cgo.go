// Copyright 2020 The Authors

package p

/*
#include <stdlib.h>
static int add(int a, int b) { return a + b; }
*/
import "C"

// TODO: first thing to fix
func A(x int) int {
	y := int(C.add(C.int(x), C.int(1)))
	z := int(C.add(C.int(y),
		C.int(2)))
	if x > 0 {
		if y > 0 {
			if z > 0 {
				if x > y {
					return 1
				}
			}
		}
	}
	// FIXME: second thing
	return y + z
}

func B(x int) int {
	_ = C.add(1, 2)
	_ = C.add(3,
		4)
	/* TODO block
	   FIXME inner */
	if x > 0 {
		if x > 1 {
			if x > 2 {
				if x > 3 {
					return 1
				}
			}
		}
	}
	return 0 // BUG: separate
}
