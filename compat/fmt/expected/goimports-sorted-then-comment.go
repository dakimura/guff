package p

import (
	"bytes"
	"fmt"

	// os doc
	"os"
	// strings doc
	"strings"
)

var (
	_ = bytes.MinRead
	_ = fmt.Sprint
	_ = os.Args
	_ = strings.Trim
)
