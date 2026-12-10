// Package shapes pins x/tools v0.53's printf rule that a wrapper forwarding
// to both a Printf-like and an Errorf-like function is Errorf-like whatever
// the order of the calls (so %w is accepted), and the kinds it does not
// promote. Measured against golangci-lint 2.16.0.
package shapes

import (
	"errors"
	"fmt"
	"log"
)

// Errorf first, then Printf (log.Printf): promoted to Errorf.
func ErrThenPrintf(format string, args ...any) error {
	err := fmt.Errorf(format, args...)
	log.Printf(format, args...)
	return err
}

// Printf first, then Errorf: Errorf.
func PrintfThenErr(format string, args ...any) error {
	log.Printf(format, args...)
	return fmt.Errorf(format, args...)
}

// Errorf first, then a Print-like forward: Print is not promoted.
func ErrThenPrint(format string, args ...any) error {
	err := fmt.Errorf(format, args...)
	log.Print(args...)
	return err
}

// Through a local Printf wrapper after the Errorf call.
func logf(format string, args ...any) { log.Printf(format, args...) }

func ErrThenLocal(format string, args ...any) error {
	err := fmt.Errorf(format, args...)
	logf(format, args...)
	return err
}

// Two levels: the outer wrapper calls an Errorf-like wrapper, then Sprintf.
func Outer(format string, args ...any) error {
	if len(args) == 0 {
		return ErrThenPrintf(format, args...)
	}
	return errors.New(fmt.Sprintf(format, args...))
}

func _(err error) {
	_ = ErrThenPrintf("a: %w", err)
	_ = PrintfThenErr("a: %w", err)
	_ = ErrThenPrint("a: %w", err)
	_ = ErrThenLocal("a: %w", err)
	_ = Outer("a: %w", err)
	logf("a: %w", err)
	_ = ErrThenPrintf("a: %d", "s")
	_ = ErrThenPrint("a: %d", "s")
	_ = Outer("a: %d", "s")
}
