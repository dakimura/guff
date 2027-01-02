package p

import "os"

/*
#include <stdlib.h>
*/
import "C"

import (
	"strings"
	"C"
	"bytes"
)

import "fmt" // last

var (
	_ = bytes.MinRead
	_ = fmt.Sprint
	_ = os.Args
	_ = strings.Trim
)

func f() { C.free(nil) }
