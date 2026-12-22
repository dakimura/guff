// Package funcs calls functions, function variables, fields and conversions
// of another package: only a declared function prints as `func path.Name(…)`.
package funcs

import (
	"io/fs"
	"path/filepath"
	"syscall"

	"example.com/wrapcheckcallee/dep"
)

func newVar() error               { return dep.New("x") }
func errorfVar() error            { return dep.Errorf("x %d", 1) }
func wrapVar(err error) error     { return dep.Wrap(err, "x") }
func wrapfVar(err error) error    { return dep.Wrapf(err, "x") }
func withStackVar(e error) error  { return dep.WithStack(e) }
func withMessage(err error) error { return dep.WithMessage(err) }
func wrapFn(err error) error      { return dep.WrapFn(err) }
func namedVar() error             { return dep.F(1, nil, 'x', nil) }
func bytesVar() error             { return dep.Bytes(nil, nil, nil, nil) }
func methodVar() error            { return dep.Method(dep.P) }

func openVar() error {
	_, err := dep.Open("x")
	return err
}

func twoVar() (int, error) { return dep.Two() }

func field() error        { return dep.V.Fn() }
func fieldPtr() error     { return dep.P.Fn() }
func fieldNamed() error   { return dep.V.Named(0, nil, 0, nil) }
func fieldPromo() error   { return dep.H.Fn() }
func fieldDeep() error    { return dep.H.Deep.Fn() }
func fieldIface() error   { return dep.H.Doer.Do() }
func method() error       { return dep.V.Do() }
func methodPromo() error  { return dep.H.Do() }
func methodErrorf() error { return dep.V.Errorf("x") }

func boxField(b dep.Box[int]) (int, error) { return b.Fn(1) }
func boxMethod(b dep.Box[string]) (string, error) {
	return b.Get()
}

func index() error    { return dep.Fns[0]() }
func mapIndex() error { return dep.FnMap["x"]() }
func result() error   { return dep.Make()() }
func generic() error  { return dep.Gen(1) }
func instance() error { return dep.Gen[int](1) }

func convStruct() error { return dep.ErrT(struct{ N int }{1}) }
func convString() error { return dep.ErrS("x") }
func convAlias() error  { return dep.ErrAlias("x") }
func convGeneric() error {
	return dep.ErrG[int, string]("x")
}
func convStd() error                 { return syscall.Errno(1) }
func convIface(e dep.ErrIface) error { return dep.ErrIface(e) }

func convWide(w dep.Wide) error { return dep.Wide(w) }
func literal() error            { return dep.Literal(nil) }
func wideZed(w dep.Wide) error  { return w.Zed(nil) }

func paren() error    { return (dep.New)("x") }
func parenGet() error { return (dep.WrapFn)(nil) }

func walk(root string) error {
	return filepath.WalkDir(root, func(p string, d fs.DirEntry, err error) error { return err })
}

type local struct {
	fn func() error
	Fn func() error
	dep.Opts
	D dep.Doer
}

func (l local) own() error      { return l.fn() }
func (l local) ownUp() error    { return l.Fn() }
func (l local) embedded() error { return l.Opts.Fn() }
func (l local) promoted() error { return l.Do() }
func (l local) iface() error    { return l.D.Do() }

func typeParam[T dep.Doer](v T) error { return v.Do() }

type doer interface {
	Do() error
	hidden() error
}

func ownIface(d doer) error  { return d.Do() }
func ownHidden(d doer) error { return d.hidden() }

func anon(d interface{ Do() error }) error { return d.Do() }

func assigned() error {
	err := dep.New("x")
	return err
}

func declared() error {
	var err = dep.New("x")
	return err
}

func constant() error {
	const e = dep.ErrS("x")
	return e
}
