package p

import (
	_ "github.com/x/y"

	_ "example.com/own/a" // own

	// os doc
	_ "fmt" /* fmt */
	_ "os"

	_ "example.com/own"
)
