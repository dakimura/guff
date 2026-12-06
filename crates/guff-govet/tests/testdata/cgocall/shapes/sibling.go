package shapes

import "unsafe"

var sibling []int
var Sibling []int

// Not a cgo file: nothing here is checked.
func notCgo(f func(unsafe.Pointer)) {
	var c chan int
	f(unsafe.Pointer(&c))
}
