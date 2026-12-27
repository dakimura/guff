package named

// int N;
import "C"

import (
	strange "example.com/dep/go-odd"
)

func F() int { return int(C.N) + strange.X }
