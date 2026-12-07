package pkg

import (
	"errors"
	"io"
)

var (
	ErrShape    = errors.New("shape")
	ErrShapeTwo = errors.New("shape two")
)

type Conn struct{}

func (*Conn) Recv() error { return io.EOF }

type Src interface{ Pull() error }

func Shape() error { return ErrShape }

func Other() error { return ErrShape }

type Errors struct{ Closed error }

var Errs = Errors{Closed: errors.New("closed")}
