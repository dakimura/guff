package aliaspkg

import "unsafe"

// P lets another package name unsafe.Pointer without importing unsafe.
type P = unsafe.Pointer

func Add(p P) P {
	return P(uintptr(p) + 1)
}
