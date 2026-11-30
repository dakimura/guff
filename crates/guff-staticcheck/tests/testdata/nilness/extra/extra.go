// Shapes beyond upstream's testdata. The `want` facts were measured by
// running honnef.co/go/tools v0.8.2 analysis/facts/nilness (go1.27.1,
// singlechecker -debug=f) on this file with the real standard library;
// functions without a `want` export no fact upstream either.

package extra

import (
	"bytes"
	"errors"
	"io"
)

type I interface{ M() }
type impl struct{}

func (*impl) M() {}

var gErr error
var gPtr *int
var gMap map[string]*int

// A concrete pointer from a std constructor, boxed.
func e1(b []byte) io.Reader { return bytes.NewReader(b) } // want e1:`nilness: \[\{NeverNil NeverNil\}\]`

// A std function returning an interface.
func e2() error { return errors.New("x") } // want e2:`nilness: \[\{NeverNil NeverNil\}\]`

// A parameter boxed: the interface is never nil, the value may be.
func e3(p *impl) I { return p } // want e3:`nilness: \[\{MaybeNil NeverNil\}\]`

// Global loads.
func e4() error { return gErr } // want e4:`nilness: \[\{MaybeNilGlobal MaybeNilGlobal\}\]`
func e5() *int  { return gPtr } // want e5:`nilness: \[\{MaybeNil MaybeNilGlobal\}\]`
func e6() *int { // want e6:`nilness: \[\{MaybeNil AlwaysNil\}\]`
	v := gPtr
	if v == nil {
		return v
	}
	return nil
}

// Map lookups: nil map, global map, parameter map.
func e7() *int { // want e7:`nilness: \[\{MaybeNil AlwaysNil\}\]`
	var m map[string]*int
	return m["a"]
}
func e8() *int { return gMap["a"] }
func e9(m map[string]*int) *int {
	v, ok := m["a"]
	if !ok {
		return nil
	}
	return v
}

// Type assertions.
func e10(x any) I     { return x.(I) } // want e10:`nilness: \[\{MaybeNil NeverNil\}\]`
func e11(x any) *impl { return x.(*impl) }
func e12(x I) I { // want e12:`nilness: \[\{MaybeNil NeverNil\}\]`
	if x == nil {
		return &impl{}
	}
	return x
}

// Phi merges of interface values.
func e13(c bool) I { // want e13:`nilness: \[\{NeverNil MaybeNil\}\]`
	var r I
	if c {
		r = &impl{}
	}
	return r
}
func e14(c bool, p *impl) I {
	if c {
		return nil
	}
	return p
}
func e15(c bool) error { // want e15:`nilness: \[\{MaybeNilGlobal MaybeNil\}\]`
	if c {
		return gErr
	}
	return nil
}

// Multiple results and Extract.
func pair() (*int, error) { return new(int), nil } // want pair:`nilness: \[\{MaybeNil NeverNil\} \{AlwaysNil AlwaysNil\}\]`
func e16() (*int, error) { // want e16:`nilness: \[\{MaybeNil NeverNil\} \{AlwaysNil AlwaysNil\}\]`
	p, err := pair()
	return p, err
}
func e17() *int { // want e17:`nilness: \[\{MaybeNil NeverNil\}\]`
	p, _ := pair()
	return p
}

// Closures, channels, func values.
func e18() func() { return func() {} } // want e18:`nilness: \[\{MaybeNil NeverNil\}\]`
func e19(ch chan *int) *int { return <-ch }
func e20() chan int         { return make(chan int) } // want e20:`nilness: \[\{MaybeNil NeverNil\}\]`
func e21() func() I         { return e18x } // want e21:`nilness: \[\{MaybeNil NeverNil\}\]`
func e18x() I               { return &impl{} } // want e18x:`nilness: \[\{NeverNil NeverNil\}\]`

// Recursion.
func e22(n int) *int {
	if n == 0 {
		return new(int)
	}
	return e22(n - 1)
}

// Loop with refinement.
func e23(xs []*int) *int { // want e23:`nilness: \[\{MaybeNil NeverNil\}\]`
	for _, x := range xs {
		if x != nil {
			return x
		}
	}
	return new(int)
}

// Type switch.
func e24(x any) *impl {
	switch v := x.(type) {
	case *impl:
		return v
	}
	return &impl{}
}

// Store / field address make the base non-nil.
type S struct{ f *int }

func e25(s *S) *S { // want e25:`nilness: \[\{MaybeNil NeverNil\}\]`
	s.f = nil
	return s
}
func e26(p *int) *int { // want e26:`nilness: \[\{MaybeNil NeverNil\}\]`
	*p = 1
	return p
}

// Slicing.
func e27(s []int) []int { return s[1:] } // want e27:`nilness: \[\{MaybeNil NeverNil\}\]`
func e28(s []int) []int { return s[:0] }
func e29(a *[4]int) []int { return a[:] }
func e30(s string) string { return s[1:] }

// A std method's fact, by (*pkg/path.T).M.
func e31(r *bytes.Reader, b []byte) error { // want e31:`nilness: \[\{MaybeNilGlobal MaybeNil\}\]`
	_, err := r.Read(b)
	return err
}

var gb bool

func cnd() bool { return gb }

// Mutual recursion: upstream analyses in declaration order, so z gets the
// fact and y, whose call back into z bails out, does not.
func z() *int { // want z:`nilness: \[\{MaybeNil NeverNil\}\]`
	x := new(int)
	if cnd() {
		y()
	}
	return x
}
func y() *int { return z() }

// A method value: StaticCallee is the bound-method wrapper, whose object is
// the method.
type T struct{}

func (*T) New() *int { return new(int) } // want New:`nilness: \[\{MaybeNil NeverNil\}\]`
func mv(t *T) *int { // want mv:`nilness: \[\{MaybeNil NeverNil\}\]`
	g := t.New
	return g()
}

// Type switch without a binding, with a nil case: upstream learns nothing.
func ts1(x error) error {
	switch x.(type) {
	case nil:
		return errors.New("")
	default:
		return x
	}
}

// Type switch with a binding: the switched value is non-nil in a case.
type E struct{}

func (*E) Error() string { return "" }
func ts2(x error) error { // want ts2:`nilness: \[\{MaybeNil NeverNil\}\]`
	switch v := x.(type) {
	case *E:
		_ = v
		return x
	}
	return errors.New("")
}
