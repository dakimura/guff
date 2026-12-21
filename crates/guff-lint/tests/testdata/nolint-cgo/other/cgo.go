package other

// #include <stdlib.h>
import "C"

// Same basename as cg/cgo.go, other lines: a directive here must not
// suppress there, nor the other way round.
func Add(a, b int) int { return int(C.abs(C.int(a))) + int(C.abs(C.int(b))) }

func Short() {} //nolint:lll,gocyclo // unused other
