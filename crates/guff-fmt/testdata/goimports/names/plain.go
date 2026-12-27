package plain

// int N;
import "C"

import (
	"os"

	"example.com/dep/plain"
)

var _ = os.Args

func F() int { return int(C.N) + plain.X }
