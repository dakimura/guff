package p

import _ "embed"

//go:embed data.txt
var single string

// A comment above the directive.
//
//go:embed data.txt
var documented []byte

var before = 1

var (
	//go:embed data.txt
	grouped string

	after = 2

	// go:embed data.txt
	spaced = 3
)

//go:embed data.txt

var detached string

var last = 5
