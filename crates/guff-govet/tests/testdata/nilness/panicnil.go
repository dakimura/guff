// The operand of panic is an `any`: a nil pointer, map or func is boxed into a
// non-nil interface first, so only a nil interface makes it "panic with nil
// value".
package panicnil

import "errors"

type doer interface{ Do() }

type named []int

func boxedNil(p *int, m map[string]int, s []int, f func(), c chan int, n named) {
	if p == nil {
		panic(p)
	}
	if m == nil {
		panic(m)
	}
	if s == nil {
		panic(s)
	}
	if f == nil {
		panic(f)
	}
	if c == nil {
		panic(c)
	}
	if n == nil {
		panic(n)
	}
}

func boxedZero(which int) {
	var p *int
	switch which {
	case 0:
		panic(p)
	case 1:
		panic((*int)(nil))
	case 2:
		panic([]int(nil))
	case 3:
		defer panic(p)
	}
	panic("done")
}

func typeParam[T ~*int | ~[]int](t T) {
	if t == nil {
		panic(t)
	}
}

func nilInterface(e any, err error, d doer) {
	if e == nil {
		panic(e) // want
	}
	if err == nil {
		panic(err) // want
	}
	if d == nil {
		panic(d) // want
	}
}

func nilConstant(which int) {
	var err error
	switch which {
	case 0:
		panic(nil) // want
	case 1:
		panic(err) // want
	case 2:
		panic(error(nil)) // want
	case 3:
		panic(errors.New("x"))
	}
}
