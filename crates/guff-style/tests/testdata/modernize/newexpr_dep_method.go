//go:build go1.26

// Methods of a dependency that share a name with a new-like function of it.
package modernize

import "example.com/dep/box"

func newexprDepFunc(n int) *int { return box.Ptr(n) }

// Silent: the method's body takes the address of a copy.
func newexprDepMethod(n int) *int { return box.Box{}.Ptr(n) }

// Silent: an interface method has no body.
func newexprDepInterface(p box.Ptrer, n int) *int { return p.Ptr(n) }
