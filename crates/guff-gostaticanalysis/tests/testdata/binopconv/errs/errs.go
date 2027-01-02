// Package errs compares errors with something else than the literal nil.
package errs

import "errors"

type V struct{ n int }

func (V) Error() string { return "" }

type MyErr interface{ Error() string }

func do() error           { return errors.New("x") }
func other() (int, error) { return 0, nil }
func log(string, ...any)  {}
func take(error)          {}

// A comparison with a boxed value is not a check of the error.
func sentinel() error {
	err := do()
	if err == (V{}) {
		return err
	}
	if err != (V{1}) {
		return nil
	}
	return err
}

func boxedZero(v V) error {
	err := do()
	if v == err {
		return err
	}
	return nil
}

// Every φ that has an edge names its line, more than once.
func lines(n int) error {
	err := do()
	for i := 0; i < n; i++ {
		if i > 3 {
			_, err = other()
		}
		if i > 5 {
			err = do()
		}
	}
	if err == nil {
		return err
	}
	return nil
}

func swapped() error {
	err := do()
	if nil != err {
		return nil
	}
	if nil == err {
		return err
	}
	return err
}

// The zero value of an error struct is not nil.
func zeroStruct() V {
	if err := do(); err != nil {
		return V{}
	}
	return V{1}
}

func zeroStructPair() (V, error) {
	if err := do(); err != nil {
		return V{}, nil
	}
	return V{1}, nil
}

// nilnesserr: err was checked, err2 is known to be nil.
func afterCheck(v V) error {
	err := do()
	_, err2 := other()
	if err2 != nil {
		return err2
	}
	if err != nil {
		if v != err2 {
			log("a %v", err2)
			take(err2)
			return err2
		}
		return err2
	}
	return nil
}

// err2 is nil and boxed values are not: nothing to say about v.
func afterCompare(v V) error {
	err := do()
	if err != nil {
		var e error = v
		if e == nil {
			return e
		}
		log("%v", e)
		return e
	}
	return nil
}

// A MyErr and the error it was converted to are nil together.
func converted(m interface {
	error
	Unwrap() error
}) error {
	var e error = m
	if err := do(); err != nil {
		if e == nil {
			log("%v", m)
			take(m)
			return m
		}
		return e
	}
	return nil
}

type S struct {
	errs []error
	arr  [2]error
	m    map[string]error
	err  error
}

// The line is that of the element read.
func elements(s *S, n int) error {
	if s.errs[0] != nil {
		return nil
	}
	if s.arr[1] != nil {
		return nil
	}
	if s.m["a"] != nil {
		return nil
	}
	if s.err != nil {
		return nil
	}
	x := s.errs[1]
	if n > 3 {
		x = do()
	}
	if x != nil {
		return nil
	}
	return do()
}

type PtrErr struct{ a int }

func (*PtrErr) Error() string { return "" }

var global PtrErr

func newPtr() *PtrErr { return nil }

// The address of a variable has the position of its declaration.
func addresses(c bool) error {
	p := &global
	if p != nil {
		return nil
	}
	var local PtrErr
	return func() error {
		q := &local
		if c {
			q = newPtr()
		}
		if q != nil {
			return nil
		}
		return q
	}()
}
