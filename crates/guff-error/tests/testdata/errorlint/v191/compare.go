// Package v191 pins the comparison branches go-errorlint v1.9.1 (golangci-lint
// 2.16.0) changed: the order of the suggested errors.Is arguments
// (isPackageLevelVar) and the `Is` method exemption (isNodeInErrorIsFunc,
// now read from the signature).
package v191

import (
	"errors"
	"io"
)

var ErrS = errors.New("s")

var ErrT = errors.New("t")

type MyErr struct{}

func (*MyErr) Error() string { return "my" }

type holder struct{ Err error }

func get() error { return nil }

// Left is a package variable, right a local: the fix puts err first.
func leftPkgVar() bool {
	err := get()
	return ErrS == err
}

// Same, negated, with a package variable from another package.
func leftQualified() bool {
	err := get()
	return io.EOF != err
}

// Unparen on the left: still a package variable.
func leftParen() bool {
	err := get()
	return (ErrS) == err
}

// Usual order: unchanged.
func rightPkgVar() bool {
	err := get()
	return err == ErrS
}

// Both package variables: unchanged.
func bothPkgVars() bool {
	return ErrS == ErrT
}

// A field is not a package variable: unchanged.
func leftField(h holder) bool {
	err := get()
	return h.Err == err
}

// A call is not a package variable: unchanged.
func leftCall() bool {
	err := get()
	return get() == err
}

// Two locals: unchanged.
func twoLocals() bool {
	a, b := get(), get()
	return a == b
}

// Right is not an error at all: the first branch already swaps.
func rightConcrete(p *MyErr) bool {
	return p == ErrS
}

// Left is an error package variable, right a concrete pointer: the package
// variable branch swaps them.
func leftPkgVarRightConcrete() bool {
	var p *MyErr
	return ErrS == p
}

// A package-level variable declared in the other file, on the left.
func leftOtherFileVar() bool {
	err := get()
	return otherErr == err
}
