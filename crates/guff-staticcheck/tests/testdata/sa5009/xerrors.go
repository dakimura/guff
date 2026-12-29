package xerr

import "golang.org/x/xerrors"

type E struct{ n int }

func (E) Error() string { return "" }

type S struct{ n int }

func (S) String() string { return "" }

func f(e E, s S) {
	_ = xerrors.Errorf("%d", "x")
	_ = xerrors.Errorf("%s %s", e, s)
	_ = xerrors.Errorf("%s")
	_ = xerrors.Errorf("%t", s)
}
