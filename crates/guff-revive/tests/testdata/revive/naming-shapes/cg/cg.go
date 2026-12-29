// Package cg is a cgo package.
package cg

/*
#include <stdint.h>
extern void cb_exported(int);

*/
import "C"

//export cb_exported
func cb_exported(the_arg C.int) {}

// noted is described.
//
//export cb_noted
func cb_noted(n C.int) C.int { return n }

func cb_plain(n C.int) C.int { return n }

//export cbDone
func cbDone() {}

func cbdone() {}
