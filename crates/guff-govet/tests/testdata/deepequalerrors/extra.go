package a

import (
	"errors"
	"reflect"
)

// Shapes beyond upstream's testdata: one per branch of containsError.

type E = error // alias: Underlying is the universe error interface

type ifaceLit interface{ Error() string } // a different interface, not errorType

type withChan struct{ c chan error } // channels are not walked

type withFunc struct{ f func() error } // signatures are not walked

type node struct {
	next *node // self-referential: the walk must stop
	err  error
}

type loop struct{ next *loop } // self-referential, no error

type box[T any] struct{ v T }

type errSlice []error

type errMapKey map[E]bool

type nested struct {
	inner struct {
		arr [2]*[]map[string]error
	}
}

func extraHas() {
	var e error
	var a E
	reflect.DeepEqual(a, a)                     // alias of error
	reflect.DeepEqual((e), (a))                 // parenthesized arguments
	reflect.DeepEqual(node{}, &node{})          // cyclic struct containing error
	reflect.DeepEqual(box[error]{}, e)          // instantiated generic struct
	reflect.DeepEqual(errSlice{}, errMapKey{})  // named slice / named map key
	reflect.DeepEqual(nested{}, errors.New("")) // deep nesting through array, pointer, slice, map
	reflect.DeepEqual(
		e,
		e,
	) // multi-line call
	if reflect.DeepEqual(e, e) { // nested in an if
	}
	_ = func() bool { return reflect.DeepEqual(e, []E{}) }
}

func extraNot() {
	var e error
	var l ifaceLit
	var anyv any
	reflect.DeepEqual(l, l)               // structurally error, not the same interface
	reflect.DeepEqual(e, l)               // only one side
	reflect.DeepEqual(withChan{}, e)      // chan error is not walked
	reflect.DeepEqual(withFunc{}, e)      // func() error is not walked
	reflect.DeepEqual(loop{}, &loop{})    // cyclic, no error
	reflect.DeepEqual(box[int]{}, e)      // generic instantiated without error
	reflect.DeepEqual(anyv, e)            // any is not error
	f := reflect.DeepEqual                // a func value, not a static callee
	f(e, e)
	reflect.DeepEqual(struct{}{}, struct{}{})
}

func generic[T error, U interface{ ~[]error }](t T, u U) {
	reflect.DeepEqual(t, t) // type parameters stop the walk
	reflect.DeepEqual(u, u)
}

// A generic type defined as another generic type: A[error]'s underlying is
// only reached through B's instantiation.
type A[P any] B[P]

type B[P any] struct{ p P }

func forwarded() {
	var e error
	reflect.DeepEqual(A[error]{}, e)
	reflect.DeepEqual(A[int]{}, e) // no error inside
}
