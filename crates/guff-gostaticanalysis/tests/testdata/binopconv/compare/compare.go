// Package compare compares interfaces with concrete values. go/ssa boxes the
// concrete side, so its nilness is known: a boxed value is never nil.
package compare

import "fmt"

type T struct{ n int }

func (T) Error() string { return "" }

type E struct{ n int }

func (*E) Error() string { return "" }

type MyBool bool

type named uint16

func sink(...any) {}

func nilWithStruct() {
	var err error
	if err == (T{}) { // impossible
		sink(1)
	}
	if err != (T{}) { // tautological
		sink(2)
	}
	if (T{1}) == err { // impossible, boxed on the left
		sink(3)
	}
}

func nilWithParam(v T, p *E) {
	var a any
	if a == v {
		sink(1)
	}
	if v != a {
		sink(2)
	}
	if a == p { // a nil *E boxed is not a nil interface
		sink(3)
	}
	if a == 5 {
		sink(4)
	}
	if "s" != a {
		sink(5)
	}
	if a == named(3) {
		sink(6)
	}
}

func learned(err error) {
	if err != nil {
		return
	}
	if err == (T{}) {
		sink(err.Error())
	}
}

// The case where they are equal says nothing about nil.
func unknown(err error, a any) {
	if err == (T{}) {
		sink(err.Error())
	}
	if a == err {
		sink(a)
	}
}

func inSwitch(err error) {
	if err != nil {
		return
	}
	switch err {
	case T{}:
		sink(1)
	case nil:
		sink(2)
	}
	var v T
	switch v {
	case err:
		sink(3)
	}
}

func tagless(e any) {
	switch {
	case e:
		sink(1)
	}
}

func typeParam[C comparable, S ~int | ~string, P *E | *T](c C, s S, p P) {
	var a any
	if a == c { // C may be an interface
		sink(1)
	}
	if a == s {
		sink(2)
	}
	if p == nil {
		sink(p == nil)
	}
}

func result(e error) MyBool {
	var b MyBool = e == T{1}
	sink(fmt.Sprint(b))
	return e != T{2}
}

// The left operand is boxed by the comparison itself.
func boxedLeft(v T, p *E) {
	var err error
	sink((T{}) == err)
	sink(v != err)
	sink(p == err)
	sink((*E)(nil) == err)
	sink(T{n: 2} != err)
	switch (T{}) {
	case err:
		sink(1)
	}
}
