package gocritic

import "errors"

type sloppyOpts struct {
	name string
	n    int
}

type sloppyBox struct{ err error }

func sloppyF() error                               { return nil }
func sloppyArgs(a, b int, s string) error          { return errors.New(s) }
func sloppyLit(f func() error) error               { return f() }
func sloppyStruct(o sloppyOpts, xs ...string) error { return nil }

func sloppySimple(a int) error {
	var err error
	if err = sloppyF(); err != nil {
		return err
	}
	if err = sloppyArgs(a+1, a*2+1, "x"); err != nil {
		return err
	}
	if err = sloppyArgs( a,a ,  "spacing" ); err != nil {
		return err
	}
	if err = (sloppyF()); err != nil {
		return err
	}
	if err = sloppyStruct(sloppyOpts{name: "a", n: 1}, []string{"x"}...); err != nil {
		return err
	}
	return nil
}

func sloppyMultiLine(a int) error {
	var err error
	if err = sloppyArgs(
		a,
		a+1,
		"multi",
	); err != nil {
		return err
	}
	if err = sloppyLit(func() error {
		// A comment the printer drops.
		if a > 1 {
			return errors.New("x")
		}
		return nil
	}); err != nil {
		return err
	}
	if err = sloppyStruct(sloppyOpts{
		name: "a",
		n:    1,
	}, "b",
		"c"); err != nil {
		return err
	}
	if err = sloppyLit(func() error { return nil }); err != nil {
		return err
	}
	return nil
}

func sloppyContexts(a int) (int, error) {
	var err error
	if err = sloppyF(); err != nil {
		return 0, err
	} else {
		a++
	}
	if a > 1 {
		a--
	} else if err = sloppyF(); err != nil {
		return a, err
	}
	g := func() error {
		if err = sloppyF(); err != nil {
			return err
		}
		return nil
	}
	return a, g()
}

func sloppyChan(ch chan error, v any, m map[string]error) error {
	var err error
	if err = <-ch; err != nil {
		return err
	}
	if err = v.(error); err != nil {
		return err
	}
	if err = m["k"]; err != nil {
		return err
	}
	return nil
}

func sloppyNotReported(b *sloppyBox) error {
	var err error
	if err = sloppyF(); (err) != nil {
		return err
	}
	if err = sloppyF(); nil != err {
		return err
	}
	if b.err = sloppyF(); b.err != nil {
		return b.err
	}
	if err = sloppyF(); err != nil {
		return errors.New("other")
	}
	if err = sloppyF(); err != nil {
		return (err)
	}
	if err = sloppyF(); err != nil {
		println("two statements")
		return err
	}
	if err := sloppyF(); err != nil {
		return err
	}
	if err = sloppyF(); err == nil {
		return err
	}
	return err
}

var sloppyPackageVar = func() error {
	var err error
	if err = sloppyF(); err != nil {
		return err
	}
	return nil
}

func sloppyCommented() error {
	var err error
	if err = sloppyLit(func() error {
		// doc of the declaration
		var a, b int // trailing
		// doc of the type
		type local struct {
			x int // trailing x
			// doc of y
			y int
		}
		const (
			// doc of c
			c = 1 // trailing c
			d = 2
		)
		_, _, _ = a, b, local{x: c, y: d} // not attached
		return nil
	}); err != nil {
		return err
	}
	if err = sloppyF( /* inline */ ); err != nil {
		return err
	}
	return nil
}
