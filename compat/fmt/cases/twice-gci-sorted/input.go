package a

import (
	"example.com/z"
	"os"
)

var (
	_ = os.Args
	_ = z.Z
)

// A second print moves what stands behind these comments once more.
var table = [ // c
]int{1, 2}

func parse(p [ // c
]byte, flags uint32) (ret int, // c
	supported bool) {
	return len(p), flags > 0
}
