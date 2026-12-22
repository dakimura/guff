// Package shapes: the interface side of the CHA lookup.
package shapes

import (
	"net/http"
	"os"
	"os/exec"
)

type one interface{ One(a, b string) }
type two interface{ Two(a, b string) }

// both embeds: the call goes through the embedding interface, so the
// implementation needs One and Two.
type both interface {
	one
	two
}

type OnlyOne struct{}

func (OnlyOne) One(s, _ string) { _ = exec.Command(s) }

type OneTwo struct{}

func (OneTwo) One(s, _ string) { _ = exec.Command(s) }
func (OneTwo) Two(s, _ string) { _ = exec.Command(s) }

func CallBoth(b both) { b.One("x", os.Getenv("A")) }

// Literal interface.
type Lit struct{}

func (Lit) Lit(s, _ string) { _ = exec.Command(s) }

type LitWrong struct{}

func (LitWrong) Lit(s, _ string) error { _ = exec.Command(s); return nil }

func CallLit(x interface{ Lit(a, b string) }) { x.Lit("x", os.Getenv("A")) }

// Generic interface and generic implementations.
type sink[T any] interface{ Put(a, b T) }

type StrSink struct{}

func (StrSink) Put(s, _ string) { _ = exec.Command(s) }

type IntSink struct{ name string }

func (IntSink) Put(n, _ int) { _ = exec.Command(os.Args[0]) }

type box[T ~string] struct{ v T }

func (box[T]) Put(s, _ T) { _ = exec.Command(string(s)) }

type wrongBox[T ~string] struct{ v T }

func (wrongBox[T]) Put(s, _ T, _ int) { _ = exec.Command(string(s)) }

func CallGeneric(s sink[string]) { s.Put("x", os.Getenv("A")) }

// A call through a type parameter.
type tp interface{ TP(a, b string) }

type TPImpl struct{}

func (TPImpl) TP(s, _ string) { _ = exec.Command(s) }

func CallTP[T tp](t T) { t.TP("x", os.Getenv("A")) }

func useTP() { CallTP(TPImpl{}) }

// An unexported method is matched by package too.
type hidden interface{ hide(a, b string) }

type Hidden struct{}

func (Hidden) hide(s, _ string) { _ = exec.Command(s) }

func CallHidden(h hidden) { h.hide("x", os.Getenv("A")) }

// Go and defer sites are edges as well.
type spawner interface{ Spawn(string, string) }

type Spawn struct{}

func (Spawn) Spawn(a, b string) { _ = exec.Command(a, b) }

func CallSpawn(s spawner) {
	go s.Spawn("ls", "x")
	defer s.Spawn(os.Getenv("B"), os.Getenv("A"))
}

// Entry has a source-typed parameter. The only same-named call is on an
// interface Entry does not implement, so it stays an entry point: reported.
type Entry struct{}

func (Entry) Serve(w http.ResponseWriter, r *http.Request) {
	_ = exec.Command(r.FormValue("c"))
	run(r)
}

func run(r *http.Request) { _ = exec.Command(r.FormValue("c")) }

type server interface {
	Serve(w http.ResponseWriter, r *http.Request)
	Stop()
}

// Served does implement it, and its one caller passes a local request.
type Served struct{}

func (Served) Serve(w http.ResponseWriter, r *http.Request) {
	_ = exec.Command(r.FormValue("c"))
}
func (Served) Stop() {}

func callServer(s server) {
	r, _ := http.NewRequest("GET", "http://localhost", nil)
	s.Serve(nil, r)
}

var _ = []any{OnlyOne{}, OneTwo{}, Lit{}, LitWrong{}, StrSink{}, IntSink{}, box[string]{}, wrongBox[string]{}, Hidden{}, Spawn{}, Entry{}, Served{}}
