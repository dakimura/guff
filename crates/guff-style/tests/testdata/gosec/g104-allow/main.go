// Package p holds G104 receivers in every shape gosec's getCallInfo tells apart.
package p

import (
	"bytes"
	"crypto/rand"
	"crypto/sha256"
	f "fmt"
	"hash"
	"hash/crc32"
	"hash/fnv"
	"io"
	mr "math/rand"
	"os"
	"strings"
)

type myHash struct{ hash.Hash }

type bufAlias = bytes.Buffer

type bufDef bytes.Buffer

func (*bufDef) Write(p []byte) (int, error) { return 0, nil }

type holder struct {
	buf  bytes.Buffer
	pbuf *bytes.Buffer
	h    hash.Hash
	al   bufAlias
	in   inner
	bytes.Buffer
}

type inner struct{ sb strings.Builder }

type box[T any] struct{ v T }

var sameFile bytes.Buffer

var fnVar = func() error { return nil }

func newBuf() *bytes.Buffer { return new(bytes.Buffer) }

func newTwo() *bytes.Buffer { return nil }

func newHash() hash.Hash { return sha256.New() }

func newSum() (h hash.Hash32) { return crc32.NewIEEE() }

func id[T any](v T) T { return v }

func (s *holder) get() *bytes.Buffer { return s.pbuf }

func hashes(h hash.Hash, h32 hash.Hash32, h64 hash.Hash64, m myHash, pm *myHash) {
	h.Write(nil)
	h32.Write(nil)
	h64.Write(nil)
	m.Write(nil)
	pm.Write(nil)
	m.Hash.Write(nil)
	s := sha256.New()
	s.Write(nil)
	sha256.New().Write(nil)
	c := fnv.New64a()
	c.Write(nil)
	hash.Hash.Write(h, nil)
	newHash().Write(nil)
	newSum().Write(nil)
}

func buffers(v bytes.Buffer, p *bytes.Buffer, sb strings.Builder, psb *strings.Builder, pw *io.PipeWriter, pp **bytes.Buffer) {
	v.Write(nil)
	p.WriteByte('a')
	p.WriteTo(nil)
	sb.WriteRune('a')
	psb.WriteString("")
	pw.CloseWithError(nil)
	pw.Close()
	(*pp).Write(nil)
	(p).Write(nil)
	(&bytes.Buffer{}).Write(nil)
	(*bytes.Buffer).WriteString(p, "")
	w := p.Write
	w(nil)
	sameFile.Write(nil)
	otherFile.Write(nil)
	new(bytes.Buffer).WriteString("")
	new(bufAlias).WriteString("")
	newBuf().Write(nil)
	newTwo().Write(nil)
	newOther().Write(nil)
	id(p).Write(nil)
	bytes.NewBuffer(nil).Write(nil)
	func() *bytes.Buffer { return p }().Write(nil)
}

func fields(s *holder, arr []bytes.Buffer, m map[string]*bytes.Buffer, b box[bytes.Buffer], pb *box[*bytes.Buffer]) {
	s.buf.Write(nil)
	s.pbuf.Write(nil)
	s.h.Write(nil)
	s.al.Write(nil)
	s.in.sb.WriteString("")
	s.Write(nil)
	s.Buffer.Write(nil)
	s.get().Write(nil)
	arr[0].Write(nil)
	m["a"].Write(nil)
	b.v.Write(nil)
	pb.v.Write(nil)
	(s.buf).Write(nil)
	os.Stdout.Write(nil)
}

func bindings(x any, bufs []*bytes.Buffer, al bufAlias, pal *bufAlias, d *bufDef) {
	al.Write(nil)
	pal.Write(nil)
	d.Write(nil)
	switch t := x.(type) {
	case *bytes.Buffer:
		t.Write(nil)
	case hash.Hash:
		t.Write(nil)
	case io.Writer:
		t.Write(nil)
	case *strings.Builder, *bytes.Reader:
		_ = t
	}
	if t, ok := x.(*bytes.Buffer); ok {
		t.Write(nil)
	}
	for _, b := range bufs {
		b.Write(nil)
	}
	var b *bytes.Buffer
	for _, b = range bufs {
		b.Write(nil)
	}
	fn := func(c *bytes.Buffer) { c.Write(nil) }
	fn(nil)
	mk := func() *bytes.Buffer { return nil }
	mk().Write(nil)
}

func generic[B interface{ *bytes.Buffer }, H hash.Hash](b B, h H) {
	h.Write(nil)
	id(h).Write(nil)
}

func packages(rd io.Reader) {
	f.Println()
	f.Fprintf(io.Discard, "")
	rand.Read(nil)
	mr.Read(nil)
	os.Unsetenv("")
	os.Setenv("", "")
	fnVar()
	(fnVar())
	(fnVar)()
	fnVar2()
	go fnVar()
	defer fnVar()
}

func shadow(rand io.Reader, os *holder) {
	rand.Read(nil)
	os.Write(nil)
}
