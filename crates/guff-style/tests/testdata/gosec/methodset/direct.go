// G702 (gosec v2.30.0) through ssautil.AllFunctions: go/types NewMethodSet lists
// unexported methods (keyed by Id, so the package matters) and promoted ones, and
// go/ssa MethodValue builds each promotion wrapper before AllFunctions walks it.
// A method reached only that way is a CHA node whose caller-less wrapper is an
// entry point, so its *http.Request parameter is tainted.
// Shapes: unexported pointer/value receivers on an exported type, and an
// unexported type (not seeded: no finding upstream either).
package direct

import (
	"net/http"
	"os/exec"
)

func run(name string)  { _ = exec.Command(name).Run() }
func run2(name string) { _ = exec.Command(name).Run() }
func run3(name string) { _ = exec.Command(name).Run() }
func run4(name string) { _ = exec.Command(name).Run() }
func run5(name string) { _ = exec.Command(name).Run() }

type T struct{}

func (*T) zz(r *http.Request) { run(r.FormValue("a")) }
func (T) yy(r *http.Request)  { run2(r.FormValue("b")) }
func (*T) Xx(r *http.Request) { run3(r.FormValue("c")) }

type u struct{}

func (*u) ww(r *http.Request) { run4(r.FormValue("d")) }

type E struct{ T }
