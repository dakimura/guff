package v191

import "errors"

var otherErr = errors.New("other")

type ErrAlias = error

type BoolAlias = bool

type T struct{}

// The usual shape: exempt.
func (T) Is(err error) bool {
	return err == ErrS
}

type NoResult struct{}

// No result: not an Is method, reported.
func (NoResult) Is(err error) {
	_ = err == ErrS
}

type TwoNames struct{}

// One field, two parameters: reported.
func (TwoNames) Is(a, b error) bool {
	return a == b
}

type NamedResult struct{}

// A named result is still `(error) bool`: exempt.
func (NamedResult) Is(err error) (ok bool) {
	ok = err == ErrS
	return
}

type AliasParam struct{}

// The parameter is compared by its type's String(): an alias of error.
func (AliasParam) Is(err ErrAlias) bool {
	return err == ErrS
}

type AliasResult struct{}

// The result through an alias of bool.
func (AliasResult) Is(err error) BoolAlias {
	return err == ErrS
}

type PtrRecv struct{}

// A pointer receiver: exempt.
func (*PtrRecv) Is(err error) bool {
	return err == ErrS
}

type G[X any] struct{ x X }

// A generic receiver: exempt.
func (G[X]) Is(err error) bool {
	return err == ErrS
}

type Lit struct{}

// A function literal inside Is: the enclosing declaration decides, exempt.
func (Lit) Is(err error) bool {
	f := func() bool { return err == ErrS }
	return f()
}

type Other struct{}

// Not named Is: reported.
func (Other) Equal(err error) bool {
	return err == ErrS
}

// A plain function named Is: reported.
func Is(err error) bool {
	return err == ErrS
}

type Variadic struct{}

// A variadic error parameter is []error: reported.
func (Variadic) Is(errs ...error) bool {
	return errs[0] == ErrS
}

type TwoResults struct{}

// Two results: reported.
func (TwoResults) Is(err error) (bool, bool) {
	return err == ErrS, true
}
