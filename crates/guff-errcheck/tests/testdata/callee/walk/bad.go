// Package walk reaches interface methods through the remaining routes:
// constraints, overlapping and unexported methods, the standard library.
package walk

import (
	"hash"
	"io"

	"example.com/errcheckcallee/dep"
)

type both interface {
	dep.Other
	dep.Closer
}

type redeclared interface {
	dep.Closer
	Close() error
}

type hidden interface{ done() error }

type outerHidden interface{ hidden }

func Overlap(b both, r redeclared, h outerHidden) {
	b.Close()
	r.Close()
	h.done()
}

type literal = interface{ dep.Middle }

type viaLiteral struct{ inner interface{ dep.Middle } }

type ptrAlias = *viaOuter

type viaOuter struct{ dep.Outer }

type viaPtrAlias struct{ *viaOuter }

func Aliases(l literal, v viaLiteral, p ptrAlias, q viaPtrAlias) {
	l.Close()
	v.inner.Close()
	p.Close()
	q.Close()
}

type hashed struct{ hash.Hash64 }

func Hashes[H hash.Hash](h H, d hash.Hash64, s hashed, w io.Writer) {
	h.Write(nil)
	d.Write(nil)
	s.Write(nil)
	w.Write(nil)
}

func Constraints[A io.ReadCloser, B interface{ io.ReadCloser }](a A, b B) {
	a.Close()
	b.Close()
}

func stream() io.ReadCloser { return nil }

func Calls() {
	stream().Close()
	stream().Read(nil)
}
