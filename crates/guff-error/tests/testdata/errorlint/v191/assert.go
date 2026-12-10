// Package v191 pins go-errorlint v1.9.1's if-initializer fix for a type
// assertion on an error: only the assertion becomes errors.AsType[T](err), so
// the condition, the else branches and the variables' scope survive.
package v191

import (
	"io/fs"
	"os"
)

type PtrErr struct{}

func (*PtrErr) Error() string { return "ptr" }

type ValErr struct{}

func (ValErr) Error() string { return "val" }

type GenErr[T any] struct{ v T }

func (*GenErr[T]) Error() string { return "gen" }

type wrap struct{ inner error }

func assertShapes(err error, errs []error, w wrap) int {
	if pe, ok := err.(*PtrErr); ok && pe != nil {
		return 1
	} else if ve, ok := err.(ValErr); ok {
		_ = ve
		return 2
	} else if _, ok := err.(*fs.PathError); !ok {
		return 3
	}

	if _, isGen := err.(*GenErr[int]); isGen {
		return 4
	}

	if pe, _ := w.inner.(*PtrErr); pe != nil {
		return 5
	}

	var pe *PtrErr
	var ok bool
	if pe, ok = errs[0].(*PtrErr); ok {
		_ = pe
		return 6
	}

	if le, ok := (errs[len(errs)-
		1]).(*os.LinkError); ok {
		_ = le
		return 7
	}

	if ve, ok := err.(
		ValErr); ok {
		_ = ve
		return 8
	}
	return 0
}
