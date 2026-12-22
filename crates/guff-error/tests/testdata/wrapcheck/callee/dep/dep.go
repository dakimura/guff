// Package dep declares every kind of thing a call can go through.
package dep

import (
	"errors"
	"fmt"
	"io"
)

type Kind byte

// MyFunc is a named function type.
type MyFunc func(k Kind, b []byte, r rune, a any) error

type ErrT struct{ N int }

func (e ErrT) Error() string { return fmt.Sprint(e.N) }

type ErrS string

func (e ErrS) Error() string { return string(e) }

// Alias and generic error types, for conversions.
type ErrAlias = ErrS

type ErrG[T any, U comparable] string

func (e ErrG[T, U]) Error() string { return string(e) }

type ErrIface interface {
	error
	Code() int
}

// Wide declares its methods out of order: go/types sorts them, exported names
// first, and leaves the embedded ones where they are.
type Wide interface {
	hidden()
	error
	Zed(interface {
		Last()
		First()
	}) error
	fmt.Stringer
	Alpha() error
}

type Opts struct {
	Fn    func() error
	Named MyFunc
}

func (o *Opts) Do() error           { return nil }
func (o *Opts) Errorf(string) error { return nil }

type Doer interface{ Do() error }

type Box[T any] struct {
	Fn func(T) (T, error)
}

func (b Box[T]) Get() (v T, err error) { return }

type Holder struct {
	Opts
	Doer Doer
	Deep struct{ Fn func() error }
}

var (
	New       = errors.New
	Errorf    = fmt.Errorf
	Wrap      = func(err error, msg string) error { return err }
	Wrapf     func(err error, format string, args ...any) error
	WithStack func(error) error
	Open      = func(name string) (io.ReadCloser, error) { return nil, nil }
	F         MyFunc
	Bytes     func(b []byte, r []rune, u []uint8, i []int32) error
	Two       func() (n int, err error)
	V         Opts
	P         = &Opts{}
	H         Holder
	Fns       []func() error
	FnMap     map[string]func() error
	Method    = (*Opts).Do
)

func Literal(v interface {
	z()
	Z() error
	A(int)
}) error {
	return nil
}
func WrapFn(err error) error      { return err }
func WithMessage(err error) error { return err }
func Make() func() error          { return nil }
func Gen[T any](v T) error        { return nil }
