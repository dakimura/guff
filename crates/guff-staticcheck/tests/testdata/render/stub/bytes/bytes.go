package bytes

type Buffer struct{ buf []byte }

func (b *Buffer) Bytes() []byte                { return b.buf }
func (b *Buffer) String() string               { return string(b.buf) }
func (b *Buffer) Write(p []byte) (int, error)  { return len(p), nil }
