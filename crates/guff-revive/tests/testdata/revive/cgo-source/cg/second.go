package cg

// #cgo CFLAGS: -DSECOND=1
// static int second(void) { return SECOND; }
import "C"

func Second() int { return int(C.second()) }

func helper() {

}
