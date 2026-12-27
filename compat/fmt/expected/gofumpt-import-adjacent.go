package a

// #include <errno.h>
import "C"

import (
	"errors"
	"runtime"
)

var (
	_ = errors.New
	_ = runtime.GC
	_ = C.EIO
)
