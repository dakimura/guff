package main

import (
	"fmt"
	"os"
)

func perms() {
	_ = os.WriteFile("a", nil, 0o644)
	_ = os.WriteFile("b", nil, 0o777)
	_ = os.Mkdir("c", 0o755)
	_ = os.Mkdir("d", 0o777)
}

func three(a, b, c int) int { return a + b + c }

func main() {
	os.Remove("x")
	os.Setenv("x", "y")
	fmt.Println("a line of more than sixty columns, all told", three(1, 2, 3))
	perms()
}
