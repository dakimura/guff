package crossfile

import (
	"errors"
	"io"
)

var otherFileErr error

// Assigns the a.go variable; the second call is not on the allowlist.
func setShared() {
	_, sharedErr = r.ReadByte()
	sharedErr = errors.New("x")
}

// Declared in a.go, compared here: every assignment is allowed, but the
// identifier has no Obj in this file, reported.
func sameFileErrFromB() bool {
	_, sameFileErr = r.ReadByte()
	return sameFileErr == io.EOF
}

// Declared and compared in b.go: traced, allowed.
func otherFileHere() bool {
	_, otherFileErr = r.ReadByte()
	return otherFileErr == io.EOF
}
