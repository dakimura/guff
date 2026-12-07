// Branches of nilnil's checks that upstream's own testdata does not reach.
package shapes

import (
	"errors"
	"io"
	"unsafe"
)

var errX = errors.New("x")

// A type parameter is none of upstream's danger kinds, whatever its
// constraint: neither `return nil, nil` nor the opposite is reported.
func typeParamPtr[T *int]() (T, error) {
	if false {
		return nil, errX
	}
	return nil, nil
}

func typeParamAny[T any](v T) (T, error) {
	return v, errX
}

func typeParamIface[T interface{ error }](v T) (T, error) {
	return v, io.EOF
}

// isNil is an identifier test: `(nil)` is not nil.
func parenNil() (*int, error) {
	if false {
		return (nil), nil
	}
	return nil, (nil)
}

// An instantiated generic named type is followed to its underlying type.
type Box[T any] *T

func genericNamed() (Box[int], error) {
	if false {
		return nil, nil
	}
	return Box[int](new(int)), errX
}

// Alias of a danger type.
type ptrAlias = *int

func aliased() (ptrAlias, error) {
	if false {
		return nil, nil
	}
	return new(int), errX
}

// uintptr: only an integer literal equal to zero is zero.
func uptr(u uintptr) (uintptr, error) {
	switch {
	case u == 1:
		return 0x0, nil
	case u == 2:
		return u, errX
	case u == 3:
		return 0, errX
	case u == 4:
		return uintptr(0), nil
	}
	return 0b0, errX
}

func unsafePtr(p unsafe.Pointer) (unsafe.Pointer, error) {
	if p == nil {
		return nil, nil
	}
	return p, errX
}

// The first checked result decides; an unchecked one before it is skipped.
func firstWins() (int, *int, error) {
	if false {
		return 0, nil, nil
	}
	return 1, new(int), errX
}

// A result that is not a danger kind is skipped, a later one still counts.
func mixed() (string, map[string]int, error) {
	if false {
		return "", nil, nil
	}
	return "a", map[string]int{}, errX
}

// Opposite on an interface value: a non-nil error with a nil value is fine.
func iface() (io.Reader, error) {
	if false {
		return nil, errX
	}
	return nil, nil
}

// A non-error last result stops the check.
func notErr() (*int, int) {
	return nil, 0
}

// The opposite report stops the walk into the function literal, as the
// nil-nil report does.
func oppositeStopsWalk() (func() (*int, error), error) {
	return func() (*int, error) {
		return nil, nil
	}, errX
}

func chans() (chan int, error) {
	if false {
		return nil, nil
	}
	return make(chan int), errX
}

func funcs() (func(), error) {
	if false {
		return nil, nil
	}
	return func() {}, errX
}
