// Package decls separates the assignments a returned identifier is traced to:
// go/parser gives every name of one declaration the same Decl, and none to a
// name declared in another file.
package decls

import (
	"os"
	"strconv"
)

type myErr struct{}

func (myErr) Error() string { return "" }

func mine() (myErr, error) { return myErr{}, nil }

var here error

func pkgHere() error {
	here = os.Chdir("x")
	return here
}

func pkgElsewhere() error {
	elsewhere = os.Chdir("x")
	return elsewhere
}

// elsewhere ends the look at this assignment before err is reached.
func elsewhereFirst() error {
	var err error
	elsewhere, err = twice()
	_, err = 1, os.Chdir("x")
	elsewhere, err = os.Chdir("y"), nil
	return err
}

func elsewhereLast() error {
	var err error
	err, elsewhere = os.Chdir("y"), nil
	return err
}

func twice() (error, error) { return nil, nil }

// siblings share the ValueSpec.
func siblings() error {
	var a, b error
	a = os.Chdir("x")
	_ = a
	return b
}

func siblingValues() error {
	var a, b = os.Chdir("x"), os.ErrExist
	_ = a
	return b
}

func siblingParams(a, b error) error {
	a = os.Chdir("x")
	_ = a
	return b
}

func siblingResults() (a, b error) {
	a = os.Chdir("x")
	return nil, b
}

func siblingShort() error {
	a, b := os.ErrExist, os.ErrInvalid
	a = os.Chdir("x")
	_ = a
	return b
}

// notError is a sibling whose type is no error.
func notError() error {
	n, err := strconv.Atoi("x")
	n, _ = strconv.Atoi("y")
	_ = n
	return err
}

func blankFirst() error {
	_, err := strconv.Atoi("x")
	return err
}

func blankError() error {
	_, err := mine()
	_, err = strconv.Atoi("x")
	return err
}

func parenAssign() error {
	var err error
	(err) = os.Chdir("x")
	return err
}

func rangeVar(errs []error) error {
	for _, err := range errs {
		if err != nil {
			return err
		}
	}
	return nil
}

func rangeAssigned(errs []error) error {
	for _, err := range errs {
		err = os.Chdir("x")
		return err
	}
	return nil
}

func typeSwitch(v any) error {
	switch err := v.(type) {
	case error:
		return err
	case string:
		err = "x"
		return os.Chdir(err)
	}
	return nil
}

func typeSwitchAssigned(v any) error {
	switch err := v.(type) {
	case myErr:
		return err
	case error:
		err = os.Chdir("x")
		return err
	}
	return nil
}

func recv(ch chan error) error {
	select {
	case err := <-ch:
		return err
	default:
	}
	return nil
}

func inInit() error {
	if err := os.Chdir("x"); err != nil {
		return err
	}
	return nil
}

func later() error {
	var err error
	if here != nil {
		return err
	}
	err = os.Chdir("x")
	return err
}

func inClosure() error {
	var err error
	err = func() error {
		err = os.Chdir("x")
		return err
	}()
	return err
}

func enclosing() error {
	var err error
	run := func() error { return err }
	err = os.Chdir("x")
	return run()
}

// The return is inside the right-hand side of the assignment it is traced to.
func inOwnRhs() error {
	var err error
	_, err = strconv.Atoi(func() string {
		_ = func() error { return err }
		return "x"
	}())
	return nil
}

func inOwnLhs(m map[string]int) error {
	var err error
	m[func() string {
		_ = func() error { return err }
		return "x"
	}()], err = strconv.Atoi("x")
	return nil
}

func constants() error {
	const (
		e = syscallErr("x")
		f
	)
	if here != nil {
		return e
	}
	return f
}

type syscallErr string

func (syscallErr) Error() string { return "" }
