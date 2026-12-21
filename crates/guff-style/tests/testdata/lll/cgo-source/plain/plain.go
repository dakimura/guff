package plain

import (
	"fmt" // a long import line inside a block, longer than sixty chars
)

// Plain is a package without cgo: nothing changes here.
var Plain = fmt.Sprint("a plain package, with a long line past sixty")
