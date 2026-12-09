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

// Declared in a.go, compared here: every assignment is allowed, so since
// v1.9.1 it is not reported.
func sameFileErrFromB() bool {
	_, sameFileErr = r.ReadByte()
	return sameFileErr == io.EOF
}

// Declared and compared in b.go: traced, allowed.
func otherFileHere() bool {
	_, otherFileErr = r.ReadByte()
	return otherFileErr == io.EOF
}
