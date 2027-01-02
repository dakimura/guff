package p

import (
	"fmt"
	"os" // os trailing
	/* two
	lines */
	"bytes" // bytes trailing
)

var (
	_ = fmt.Sprint
	_ = os.Args
	_ = bytes.MinRead
)
