package p

import (
	"fmt"
	"os"
)

/*
#include <stdlib.h>
*/
import "C"

import (
	"C"
	"bytes"
	"strings"
)

// last

var (
	_ = bytes.MinRead
	_ = fmt.Sprint
	_ = os.Args
	_ = strings.Trim
)

func f() { C.free(nil) }
