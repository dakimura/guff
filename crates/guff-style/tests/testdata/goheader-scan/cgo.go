// Copyright 2014 Example Corp
// SPDX-License-Identifier: MIT

package scan

/*
int twice(int x) { return x + x; }
*/
import "C"

// Twice calls into C.
func Twice(x int) int { return int(C.twice(C.int(x))) }
