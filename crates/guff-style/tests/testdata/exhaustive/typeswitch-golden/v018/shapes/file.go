// Shapes for exhaustive v0.18's type switch changes that the upstream
// testdata does not spell out: interface-typed cases (#8), the `error`
// special case through an alias (#11), generic defined types (#12) and
// the `[…]` suffix of generic aliases (#13).
package shapes

import "errors"

type J interface{ j() }
type K interface{ k() }

type A struct{}

func (*A) j() {}

type B struct{}

func (B) j() {}
func (B) k() {}

// A generic defined type is never needed, with either receiver form.
type G[T any] struct{}

func (G[T]) j() {}

type PG[T any] struct{}

func (*PG[T]) j() {}

type GA[T any] = A        // generic alias of a defined type: `GA[…]`
type GP[T any] = *B       // generic alias of a pointer
type GI = G[int]          // alias of a generic instance: not a name of anything
type GPI = *PG[string]    // pointer to a generic instance: likewise
type AJ = J               // alias of an interface
type ALit = interface{ k() }

func interfaceCases[P J, Q any](x J) {
	switch x.(type) { // missing everything
	}

	switch x.(type) { // K removes B and *B only
	case K:
	}

	switch x.(type) { // alias of an interface
	case *A:
	case AJ:
	}

	switch x.(type) { // interface literal through an alias
	case ALit:
	}

	switch x.(type) { // the switch's own interface removes everything
	case J:
	}

	switch x.(type) { // a type parameter case removes nothing
	case P:
	}

	switch x.(type) { // nor does one constrained by any
	case Q:
	}

	switch x.(type) { // generic instances are not needed and remove nothing
	case G[int]:
	case *PG[int]:
	}

	switch x.(type) { // the same through aliases
	case GI:
	case GPI:
	}

	switch x.(type) { // a generic alias case removes what it denotes
	case *GA[float64]:
	case GP[int]:
	}

	switch x.(type) { // interface{ any } removes everything
	case interface{ any }:
	}

	switch x.(type) { // nil and an interface case
	case nil:
	case K:
	}
}

type E = error
type E2 = E
type ME error

type myErr struct{}

func (*myErr) Error() string { return "" }

func errorSwitches() {
	var e1 error = errors.New("")
	var e2 E = e1
	var e3 E2 = e1
	var e4 ME = e1

	switch e1.(type) {
	}
	switch e2.(type) { // alias of error: not checked
	}
	switch e3.(type) { // alias of an alias of error: not checked
	}
	switch e4.(type) { // defined type over error: checked
	case *myErr:
	}

	//exhaustive:enforce
	switch e2.(type) { // enforced: checked
	case *myErr:
	}
}
