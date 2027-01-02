// Package external boxes types of package dep. guff leaves the methods of dep's
// plain types out of the call graph; those that call back into this package
// through an embedded interface must stay. gosec reads the argument one to the
// right of the parameter at an invoke, hence the spare parameters.
package external

import (
	"net/http"
	"os/exec"

	"example.com/dep"
)

var sink []any

func box(v ...any) { sink = append(sink, v...) }

type named struct{}

func (named) Run(a, b, c string) {
	_ = exec.Command(a) // want: Handler -> dep.Named.Run -> here
}

type nested struct{}

func (*nested) Deep(a, b, c string) {
	_ = exec.Command(a) // want: Handler -> (*dep.Nested).Deep -> here
}

type generic struct{}

func (generic) Do(a, b, c string) *generic {
	_ = exec.Command(a) // want: Handler -> (*dep.Generic[*generic]).Do -> here
	return nil
}

type inner struct{}

func (*inner) Bare(a, b string) {
	_ = exec.Command(a) // want: Handler -> (struct{...}).Bare -> here
}

type putter struct{}

func (*putter) Put(a, b string) {
	_ = exec.Command(a) // want: from Handler, next to dep's own Put methods
}

type baser struct{}

func (*baser) Base(a, b string) {
	_ = exec.Command(a) // only ever a constant
}

type loose struct{}

func (*loose) run(a string) {
	_ = exec.Command(a) // want: a static call, whether or not loose is ever boxed
}

// Handler is an entry point: its request is tainted.
func Handler(w http.ResponseWriter, r *http.Request) {
	arg := r.FormValue("arg")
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
