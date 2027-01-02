package own

// int N;
import "C"

import (
	"example.com/names/lib/v1x"
)

func F() int { return int(C.N) + lib.X }
