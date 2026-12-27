package p

/*
#include <stdlib.h>
*/
import "C"

import (
	"os"
	"strings"
)

var (
	_ = C.CString("")
	_ = os.Args
	_ = strings.Trim
)
