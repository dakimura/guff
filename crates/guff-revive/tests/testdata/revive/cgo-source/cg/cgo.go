// Package cg is a cgo package: revive reads this file, not cmd/cgo's output.
package cg

/*
#include <stdlib.h>
#include <string.h>

//no space after the slashes
static int add(int a, int b) { return a + b; }

static void noop(void) {}
*/
import "C"

import (
	"errors"
	"fmt"
	"unsafe"
)

// Add calls C.
func Add(a, b int) int {

	return int(C.add(C.int(a), C.int(b)))
}

func Free(p unsafe.Pointer) {
	C.free(p)
}

//export Exported
func Exported() {}

// Len is a long line of cgo calls that cmd/cgo rewrites into something much longer than this one.
func Len(s string) int {
	cs := C.CString(s)
	defer C.free(unsafe.Pointer(cs))
	return int(C.strlen(cs))
}

func unused_name(this_param int) int {
	if this_param > 0 {
		return 1
	} else {
		return 2
	}
}

//revive:disable:exported
type T struct{}

func (t *T) M() { C.noop() }

//revive:enable:exported

type U struct{}

func Err() error {
	errors.New("dropped")
	return errors.New("Capitalised.")
}

// Fmt has a fix upstream never attaches in a cgo file.
func Fmt(n int) error {
	return errors.New(fmt.Sprintf("cgo %d", n))
}
