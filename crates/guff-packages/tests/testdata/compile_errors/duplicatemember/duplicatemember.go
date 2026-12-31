// Package duplicatemember has types with two members of one name: a field and
// a method, or a method an interface gets twice. An interface embedded twice,
// or two that agree on the signature, are fine.
package duplicatemember

import "io"

type plain struct{ f, g int }

func (*plain) f() {}

type generic[P any] struct{ v P }

func (generic[P]) v() {}

type embeds struct{ io.Reader }

func (embeds) Reader() {}

type twice interface {
	m()
	m(int)
}

type clash interface {
	io.Reader
	Read() int
	io.Closer
	closer
}

type closer interface{ Close() }

type fine interface {
	io.Reader
	io.ReadCloser
	Read(p []byte) (n int, err error)
}
