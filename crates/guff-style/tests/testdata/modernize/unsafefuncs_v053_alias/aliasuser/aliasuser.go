package aliasuser

import "example.com/aliaspkg"

// This package does not import unsafe, so unsafefuncs skips it.
func _(p aliaspkg.P) aliaspkg.P {
	return aliaspkg.P(uintptr(p) + 1)
}
