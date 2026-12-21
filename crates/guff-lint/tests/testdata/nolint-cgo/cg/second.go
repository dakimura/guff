package cg

// static int sub(int a, int b) { return a - b; }
import "C"

func Second() int { return int(C.sub(C.int(3), C.int(4))) + 123456 } //nolint:lll

func Second2() {} //nolint:lll,gocyclo // unused in the second cgo file
