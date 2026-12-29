// Package aliased has a method whose receiver is an unexported alias of the
// exported type: nothing the type says leads there.
package aliased

import "C"

type handle = *Handle

// Fd returns a C type.
func (h handle) Fd() (C.int, error) { return 0, nil }
