// Package graph has sinks whose answer depends on who calls the function.
package graph

import (
	"log"
	"net/http"
	"os"
	"os/exec"
)

// The first sinks are settled inside their own function; `run` and `phi` are
// not, and the ones already found must survive looking again.
func first() {
	_ = exec.Command(os.Getenv("FIRST")) // want
}

func run(cmd string) {
	_ = exec.Command(cmd) // want: from Handler
}

func quiet(cmd string) {
	_ = exec.Command(cmd) // only ever a constant
}

func phi(cmd string, own bool) {
	if own {
		cmd = os.Getenv("PHI")
	}
	_ = exec.Command(cmd) // want: the environment, whatever the callers pass
}

func last() {
	_ = exec.Command(os.Getenv("LAST")) // want
}

// Handler is an entry point: its request is tainted.
func Handler(w http.ResponseWriter, r *http.Request) {
	run(r.FormValue("cmd"))
	quiet("ls")
	phi("ls", true)
	first()
	last()
}

// A second rule whose only sink needs no caller.
func logs() {
	log.Print(os.Getenv("LOG")) // want
}

type runner struct{ name string }

func (r *runner) exec(cmd string) {
	_ = exec.Command(cmd) // want: from the closure in Closure
}

// Closure passes the request through a captured variable.
func Closure(r *http.Request) {
	x := &runner{}
	arg := r.FormValue("arg")
	f := func() { x.exec(arg) }
	f()
	logs()
}
