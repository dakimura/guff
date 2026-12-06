// Package crossfile pins the one place where errorlint's allowlist depends on
// which file a variable is declared in.
//
// Upstream's assigningCallExprs starts with `if subject.Obj == nil { return
// nil }`. ast.Ident.Obj is go/parser's per-file resolution: a local, or a
// package-level variable declared in the same file, has one; a package-level
// variable declared in another file of the package does not. So an error
// variable declared in b.go and compared here has no assigning calls, and the
// comparison is reported even when the call that set it is on the allowlist
// ((*bytes.Reader).ReadByte with io.EOF). The same comparison on a variable
// declared in this file is allowed.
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

// Declared in b.go: no Obj, reported.
func otherFile() bool {
	_, otherFileErr = r.ReadByte()
	return otherFileErr == io.EOF
}

// Sentinel on the left: same answer.
func otherFileReversed() bool {
	_, otherFileErr = r.ReadByte()
	return io.EOF == otherFileErr
}

// A local copied from the other-file variable: the recursion into the
// right-hand identifier stops at its missing Obj, so no call is found.
func copiedFromOtherFile() bool {
	_, otherFileErr = r.ReadByte()
	e := otherFileErr
	return e == io.EOF
}

// The other-file variable assigned from a local that is traced: the subject
// itself has no Obj, so the local is never reached.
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
