// Package shapes holds the declarations ineffassign's check-escaping-errors
// does and does not apply to. With the flag on, a variable declared in a
// `var` spec whose type is the bare identifier `error` never escapes, so the
// first store in each "flagged" function below is reported; with it off,
// taking its address hides every store.
package shapes

import (
	"errors"
	"os"
)

type MyErr error

type wrapper struct{ err error }

var pkgErr error

func f() error { return errors.New("x") }

func sink(p *error) {}

func sinkAny(p any) {}

// flagged: plain `var err error`, then &err.
func plainVar() error {
	var err error
	sink(&err)
	err = f()
	err = f()
	return err
}

// flagged: the type on a multi-name spec.
func multiName() (int, error) {
	var n, err error
	sink(&err)
	err = f()
	err = f()
	return 0, errors.Join(n, err)
}

// flagged: a spec with both a type and a value.
func typedWithValue() error {
	var err error = f()
	sink(&err)
	err = f()
	err = f()
	return err
}

// flagged: a method call on err (`err.Error()` escapes via the selector).
func selector() string {
	var err error
	_ = err.Error()
	err = f()
	err = f()
	return err.Error()
}

// flagged: grouped var block inside the function.
func grouped() error {
	var (
		a   int
		err error
	)
	_ = a
	sink(&err)
	err = f()
	err = f()
	return err
}

// not flagged: any mention inside a function literal escapes on its own
// (fundept > 0), which the flag does not change.
func capturedByAddr() error {
	var err error
	func() { sink(&err) }()
	err = f()
	err = f()
	return err
}

// not flagged: likewise, assigned inside a function literal.
func assignedInClosure() error {
	var err error
	sink(&err)
	func() { err = f() }()
	err = f()
	return err
}

// not flagged: `:=` declares through an AssignStmt.
func shortDecl() error {
	err := f()
	sink(&err)
	err = f()
	err = f()
	return err
}

// not flagged: `var err = f()` has no type.
func untyped() error {
	var err = f()
	sink(&err)
	err = f()
	err = f()
	return err
}

// not flagged: a named error type is not the identifier `error`.
func namedType() error {
	var err MyErr
	sink((*error)(&err))
	err = f()
	err = f()
	return err
}

// not flagged: a qualified type is not an identifier.
func qualifiedType() error {
	var err *os.PathError
	sinkAny(&err)
	err = &os.PathError{}
	err = &os.PathError{}
	return err
}

// not flagged: a parameter is a Field.
func param(err error) error {
	sink(&err)
	err = f()
	err = f()
	return err
}

// not flagged: a named result is a Field.
func namedResult() (err error) {
	sink(&err)
	err = f()
	err = f()
	return err
}

// not flagged: a package-level variable escapes when it is declared.
func pkgLevel() error {
	sink(&pkgErr)
	pkgErr = f()
	pkgErr = f()
	return pkgErr
}

// not flagged: a struct field is not a variable.
func field() error {
	var w wrapper
	sink(&w.err)
	w.err = f()
	w.err = f()
	return w.err
}

// flagged by name alone: a local type called `error` still matches.
func shadowedErrorType() int {
	type error int
	var e error
	p := &e
	e = 1
	e = 2
	_ = p
	return int(e)
}
