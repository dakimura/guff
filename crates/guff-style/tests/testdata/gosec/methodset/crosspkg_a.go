// G702 (gosec v2.30.0) through ssautil.AllFunctions: go/types NewMethodSet lists
// unexported methods (keyed by Id, so the package matters) and promoted ones, and
// go/ssa MethodValue builds each promotion wrapper before AllFunctions walks it.
// A method reached only that way is a CHA node whose caller-less wrapper is an
// entry point, so its *http.Request parameter is tainted.
// Helper package for crosspkg: an unexported method promoted across packages.
package a

import "os/exec"

func runA(name string) { _ = exec.Command(name).Run() }

type Inner struct{}

// unexported method of another package's type: promoted into b.Outer's method set.
func (*Inner) dup(s string) { runA(s) }

type Iface interface{ Do(string) }
