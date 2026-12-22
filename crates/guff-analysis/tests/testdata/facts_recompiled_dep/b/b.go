package b

import (
	"fmt"

	"example.com/a"
)

func Logf(format string, args ...any) {
	a.A()
	fmt.Printf(format, args...)
}

func Pure(x int) int { return x + 1 }
