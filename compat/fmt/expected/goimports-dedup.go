package p

import (
	"fmt" // kept
	"fmt" // kept too
	x "fmt"
	"os"

	"bytes"
)

var (
	_ = bytes.MinRead
	_ = fmt.Sprint
	_ = os.Args
	_ = x.Sprint
)
