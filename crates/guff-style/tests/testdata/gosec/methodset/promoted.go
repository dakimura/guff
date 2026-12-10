// G702 (gosec v2.30.0) through ssautil.AllFunctions: go/types NewMethodSet lists
// unexported methods (keyed by Id, so the package matters) and promoted ones, and
// go/ssa MethodValue builds each promotion wrapper before AllFunctions walks it.
// A method reached only that way is a CHA node whose caller-less wrapper is an
// entry point, so its *http.Request parameter is tainted.
// Shapes: methods of an unexported embedded type promoted into an exported one.
package promoted

import (
	"net/http"
	"os/exec"
)

func run1(name string) { _ = exec.Command(name).Run() }
func run2(name string) { _ = exec.Command(name).Run() }
func run4(name string) { _ = exec.Command(name).Run() }

type base struct{}

func (*base) zz(r *http.Request) { run1(r.FormValue("a")) }
func (base) yy(r *http.Request)  { run2(r.FormValue("b")) }

type Outer struct{ base }

type V struct{}

func (V) vv(r *http.Request) { run4(r.FormValue("d")) }
