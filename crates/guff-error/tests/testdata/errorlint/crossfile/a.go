// Package crossfile pins where errorlint's allowlist trace starts.
//
// go-errorlint v1.9.0 started assigningCallExprs with `if subject.Obj == nil
// { return nil }` — go/parser's per-file resolution, so a package-level
// variable declared in another file of the package was never traced and its
// comparisons were reported. v1.9.1 (golangci-lint 2.16.0) resolves the
// subject with `TypesInfo.ObjectOf(subject).(*types.Var)` instead: which file
// declares the variable no longer matters, and every assignment in the
// package is followed.
package crossfile

import (
	"bytes"
	"errors"
	"io"
)

// Keeps the tree building after --fix rewrites comparisons to errors.Is.
var _ = errors.Is

var sameFileErr error

// Declared here, assigned in b.go too.
var sharedErr error

var r = bytes.NewReader(nil)

// Declared in this file: traced to ReadByte, allowed.
func sameFile() bool {
	_, sameFileErr = r.ReadByte()
	return sameFileErr == io.EOF
}

// Declared in b.go: traced since v1.9.1, allowed.
func otherFile() bool {
	_, otherFileErr = r.ReadByte()
	return otherFileErr == io.EOF
}

// Sentinel on the left: same answer.
func otherFileReversed() bool {
	_, otherFileErr = r.ReadByte()
	return io.EOF == otherFileErr
}

// A local copied from the other-file variable: the recursion follows it to
// ReadByte, allowed.
func copiedFromOtherFile() bool {
	_, otherFileErr = r.ReadByte()
	e := otherFileErr
	return e == io.EOF
}

// The other-file variable assigned from a local that is traced: allowed.
func otherFileFromLocal() bool {
	_, e := r.ReadByte()
	otherFileErr = e
	return otherFileErr == io.EOF
}

// A local copied from the same-file variable: traced, allowed.
func copiedFromSameFile() bool {
	_, sameFileErr = r.ReadByte()
	e := sameFileErr
	return e == io.EOF
}

// Declared in this file and assigned in b.go, once from a call that is not on
// the allowlist: every assignment in the package counts, reported.
func sameFileAssignedElsewhere() bool {
	return sharedErr == io.EOF
}

// A switch on the other-file variable goes through the same check.
func otherFileSwitch() int {
	_, otherFileErr = r.ReadByte()
	switch otherFileErr {
	case io.EOF:
		return 1
	}
	return 0
}

// A plain local: allowed.
func local() bool {
	_, err := r.ReadByte()
	return err == io.EOF
}
