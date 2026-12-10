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
	return &MyError{}
}

// This should NOT be flagged when assert checking is disabled
func TypeAssertionDirect() {
	err := doSomething()
	me, ok := err.(*MyError)
	if ok {
		fmt.Println("got my error:", me)
	}
}

// This should still be flagged, comparison checking remains enabled
func CompareWithEquals() {
	err := doSomething()
	if err == ErrSentinel { // want "comparing with == will fail on wrapped errors. Use errors.Is to check for a specific error"
		fmt.Println("sentinel error")
	}
}
