package d

import (
	"fmt"

	"example.com/c"
)

func Logf(format string, args ...any) {
	c.C()
	fmt.Printf(format, args...)
}

func Pure(x int) int { return x + 1 }
