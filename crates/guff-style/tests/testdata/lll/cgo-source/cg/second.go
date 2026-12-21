package cg

// #include <stdlib.h>
import "C"

var _ = "second cgo file: a long line on line five, past sixty"

func Second(n int) unsafe_size { return unsafe_size(C.size_t(n)) + unsafe_size(C.size_t(n)) }

type unsafe_size = C.size_t
