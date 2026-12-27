package p

import (
	_ "example.com/own/a" // own
	_ "github.com/x/y"
	// os doc
	_ "os"
	_ "fmt" /* fmt */
	_ "example.com/own"
)
