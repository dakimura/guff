package lower

// int n;
import "C"

import (
	"example.com/dep/go-odd"
)

func F() int { return int(C.n) + strange.X }
