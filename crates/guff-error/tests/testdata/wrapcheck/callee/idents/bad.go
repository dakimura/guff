// Package idents calls what a bare identifier can name, which only
// report-internal-errors looks at.
package idents

type Err string

func (e Err) Error() string { return string(e) }

type errAlias = Err

type ErrG[T any, U comparable] string

func (e ErrG[T, U]) Error() string { return string(e) }

type coder interface {
	error
	Code() int
}

type fnType func(b []byte, r rune, v interface{}, w any) error

var (
	pkgVar   func() error
	pkgNamed fnType
)

func decl(b []byte, u []uint8, r []rune, i []int32) error { return nil }
func gen[T any](v T) (err error)                          { return nil }

func callDecl() error  { return decl(nil, nil, nil, nil) }
func callGen() error   { return gen(1) }
func callInst() error  { return gen[int](1) }
func callVar() error   { return pkgVar() }
func callNamed() error { return pkgNamed(nil, 0, nil, nil) }
func paren() error     { return (pkgVar)() }

func param(f func(n int) error) error { return f(1) }
func paramNamed(f fnType) error       { return f(nil, 0, nil, nil) }
func paramGen[T any](f func(T) error, v T) error {
	return f(v)
}

func localVar() error {
	f := func() (int, error) { return 0, nil }
	_, err := f()
	return err
}

func shadow() error {
	pkgVar := pkgVar
	return pkgVar()
}

func conv() error             { return Err("x") }
func convAlias() error        { return errAlias("x") }
func convError(e Err) error   { return error(e) }
func convCoder(c coder) error { return coder(c) }

func convLocal() error {
	type inner struct{ Err }
	return inner(struct{ Err }{"x"})
}

func convParam[E coder](e E) error { return E(e) }

func paramIface(f func(interface {
	b()
	Z()
	a()
	A()
}) error) error {
	return f(nil)
}

func builtins(a, b Err) error { return max(a, b) }
