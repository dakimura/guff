package main

import "os"

func main() {
	os.Remove("x") // errcheck finding, dropped by the typecheck issue
	var s string = 5
	_ = s
}
