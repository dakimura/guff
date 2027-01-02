// Package good compiles; its findings and directives are silenced by the
// broken package next to it.
package good

import "os"

func Remove() { os.Remove("x") }

func Unused() {} //nolint:errcheck,nosuchlinter
