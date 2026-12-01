//go:debug bar=1
package b

import _ "github.com/dakimura/guff/compat/golden/cases/godebug-depfailed/a"

func G() { var x int; x = 1; _ = x }
