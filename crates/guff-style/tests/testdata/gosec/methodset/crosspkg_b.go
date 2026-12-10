// G702 (gosec v2.30.0) through ssautil.AllFunctions: go/types NewMethodSet lists
// unexported methods (keyed by Id, so the package matters) and promoted ones, and
// go/ssa MethodValue builds each promotion wrapper before AllFunctions walks it.
// A method reached only that way is a CHA node whose caller-less wrapper is an
// entry point, so its *http.Request parameter is tainted.
// Shapes: embedded value/pointer/interface fields, a same-named unexported
// method from another package (distinct Id, not ambiguous), value-type embedding.
package b

import (
	"net/http"
	"os/exec"

	"example.com/crosspkg/a"
)

func run1(name string) { _ = exec.Command(name).Run() }
func run2(name string) { _ = exec.Command(name).Run() }
func run3(name string) { _ = exec.Command(name).Run() }
func run4(name string) { _ = exec.Command(name).Run() }
func run5(name string) { _ = exec.Command(name).Run() }

type base struct{}

func (*base) zz(r *http.Request) { run1(r.FormValue("a")) }
func (base) yy(r *http.Request)  { run2(r.FormValue("b")) }

// Exported type embedding an unexported type: zz/yy are promoted.
type Outer struct {
	base
	*a.Inner
	a.Iface
}

// Same name as a.Inner.dup but in package b: distinct identity, not ambiguous.
func (*Outer) dup(r *http.Request) { run3(r.FormValue("c")) }

type V struct{}

func (V) vv(r *http.Request) { run4(r.FormValue("d")) }

type W struct{ V }

func (w W) Use(s string) { run5(s) }
