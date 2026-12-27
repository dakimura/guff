package p

import (
	"os" // os trailing
	"fmt" /* two
	lines */
	"bytes" // bytes trailing
)

var (
	_ = fmt.Sprint
	_ = os.Args
	_ = bytes.MinRead
)
