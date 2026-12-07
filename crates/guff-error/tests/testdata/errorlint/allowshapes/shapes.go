package allowshapes

import (
	"errors"
	"io"

	"example.com/pkg"
)

// errorlint's --fix rewrites to errors.Is without adding the import.
var _ = errors.Is

// An exact pair whose function is a method on a pointer receiver.
func Method(c *pkg.Conn) {
	if err := c.Recv(); err == io.EOF {
		return
	}
}

// The same method name reached through an interface.
func Iface(s pkg.Src) {
	err := s.Pull()
	if err == io.EOF {
		return
	}
}

// An exact pair is not a prefix: `example.com/pkg.Oth` does not allow Other.
func NotExact() {
	err := pkg.Other()
	if err == pkg.ErrShape {
		return
	}
}

// A wildcard without `fun` allows any function.
func AnyFun() {
	err := pkg.Other()
	if err == pkg.ErrShapeTwo {
		return
	}
}

// The value switch consults the same list.
func Switch() {
	err := pkg.Shape()
	switch err {
	case pkg.ErrShape:
	}
}

// The value switch with one allowed and one disallowed case.
func SwitchMixed() {
	err := pkg.Other()
	switch err {
	case pkg.ErrShapeTwo:
	case pkg.ErrShape:
	}
}

// A call directly in the comparison.
func Direct() {
	if pkg.Shape() == pkg.ErrShape {
		return
	}
	if pkg.Other() != pkg.ErrShape {
		return
	}
}

// Traced through an intermediate identifier.
func Traced() {
	e := pkg.Shape()
	err := e
	if err != pkg.ErrShape {
		return
	}
}

// Every assignment must be allowed.
func Mixed(b bool) {
	err := pkg.Shape()
	if b {
		err = pkg.Other()
	}
	if err == pkg.ErrShape {
		return
	}
}

// An entry with no `fun` never matches a call exactly.
func ErrOnly() {
	err := pkg.Other()
	if err == io.ErrUnexpectedEOF {
		return
	}
}

// The default table still applies next to the user's pairs.
func Defaults(r io.Reader) {
	var b [1]byte
	_, err := r.Read(b[:])
	if err == io.EOF {
		return
	}
}

type local struct{ ErrGone error }

// A sentinel reached through a field is named by the field's declaring
// package, not by what is left of the dot: `example.com/pkg.Closed`.
func Field() {
	err := pkg.Shape()
	if err == pkg.Errs.Closed {
		return
	}
}

// The same through a local struct value:
// `example.com/errorlintup/allowshapes.ErrGone`.
func LocalField(l local) {
	err := pkg.Shape()
	if err == l.ErrGone {
		return
	}
}
