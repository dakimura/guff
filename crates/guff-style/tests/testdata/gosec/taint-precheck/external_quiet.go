// Package externalquiet has the types and calls of package external with a
// constant argument: the same edges, and nothing to report.
package externalquiet

import (
	"net/http"
	"os/exec"

	"example.com/dep"
)

var sink []any

func box(v ...any) { sink = append(sink, v...) }

type named struct{}

func (named) Run(a, b, c string) {
	_ = exec.Command(a)
}

type nested struct{}

func (*nested) Deep(a, b, c string) {
	_ = exec.Command(a)
}

type generic struct{}

func (generic) Do(a, b, c string) *generic {
	_ = exec.Command(a)
	return nil
}

type inner struct{}

func (*inner) Bare(a, b string) {
	_ = exec.Command(a)
}

type putter struct{}

func (*putter) Put(a, b string) {
	_ = exec.Command(a)
}

type baser struct{}

func (*baser) Base(a, b string) {
	_ = exec.Command(a)
}

type loose struct{}

func (*loose) run(a string) {
	_ = exec.Command(a)
}

// Handler is an entry point: its request is tainted.
func Handler(w http.ResponseWriter, r *http.Request) {
	const arg = "ls"
	box(named{}, &nested{}, generic{}, &dep.Plain{}, dep.Level(1), r.URL)

	var n interface {
		dep.Runner
		Extra()
	} = dep.Named{}
	n.Run("", "", arg)

	var d interface {
		dep.Deeper
		Extra()
	} = &dep.Nested{}
	d.Deep("", "", arg)

	var g interface {
		dep.Doer[*generic]
		Extra()
	} = &dep.Generic[*generic]{}
	g.Do("", "", arg)

	var b interface {
		Bare(a, b string)
		Put(a, b string)
	} = struct {
		*inner
		*dep.Plain
	}{}
	b.Bare("", arg)

	for _, p := range []interface{ Put(a, b string) }{&putter{}, &dep.Plain{}, dep.Level(2)} {
		p.Put("", arg)
	}
	for _, p := range []interface{ Base(a, b string) }{&baser{}, &dep.Plain{}} {
		p.Base("", "ls")
	}
	(&loose{}).run(arg)
}
