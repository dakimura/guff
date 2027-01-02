package a

import (
	"os"

	"example.com/z"
)

var (
	_ = os.Args
	_ = z.Z
)

// A second print moves what stands behind these comments once more.
var table = []int{ // c
	1, 2}

func parse(p []byte, // c
	flags uint32) (ret int, // c
	supported bool) {
	return len(p), flags > 0
}
