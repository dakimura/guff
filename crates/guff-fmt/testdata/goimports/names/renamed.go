package renamed

// int N;
import "C"

import (
	"os"

	"example.com/dep/go-odd"
)

var _ = os.Args

func F() int { return int(C.N) + strange.X }
