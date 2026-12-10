package testdata

import (
	"errors"
	"fmt"
)

var ErrSentinel = errors.New("sentinel error")

type MyError struct{}

func (*MyError) Error() string {
	return "my custom error"
}

func doSomething() error {
	return ErrSentinel
}

// This should NOT be flagged when comparison checking is disabled
func CompareWithEquals() {
	err := doSomething()
	if err == ErrSentinel {
		fmt.Println("sentinel error")
	}
}

// This should still be flagged, assert checking remains enabled
func TypeAssertionDirect() {
	err := doSomething()
	me, ok := err.(*MyError) // want "type assertion on error will fail on wrapped errors. Use errors.As to check for specific errors"
	if ok {
		fmt.Println("got my error:", me)
	}
}
