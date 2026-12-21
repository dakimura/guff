package cg

/*
#include <stdlib.h>
static int add(int a, int b) { return a + b; } //nolint:lll // preamble
*/
import "C"

// Add is a long line that is far too long for the limit we set here.
func Add(a, b int) int { return int(C.add(C.int(a), C.int(b))) } //nolint:lll // why

// Other is a long line that is far too long for the limit set here.
func Other(a, b int) int { return int(C.add(C.int(a), C.int(b))) }

//nolint:lll // the whole function
func Whole(a, b int) int {
	return int(C.add(C.int(a), C.int(b))) + int(C.add(C.int(a), C.int(b)))
}

func Unused() {} //nolint:lll,gocyclo // nothing long here

func Lead() {} //nolint:lll,gocyclo

func Bare() int { return int(C.add(C.int(1), C.int(2))) + 1234567 } //nolint
