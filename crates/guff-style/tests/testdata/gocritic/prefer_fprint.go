// preferFprint and preferStringWriter quote their captures the way ruleguard
// renders them: the source as written (a `$*args` capture runs from the first
// argument to the last, line breaks and comments included), `&x` before a `.`
// without its `&`, and anything over 95 bytes cut to `<...>` in the message
// only. guff re-printed them. Measured against golangci-lint 2.16.0; the golden
// case gocritic-wrapperfunc pins the result. No two fixes overlap here, so the
// fix tier compares each one (prefer_fprint_overlap.go has the shapes where
// both checkers rewrite the same call).
package wrapperfunc

import (
	"bytes"
	"fmt"
	"io"
)

type sw struct{}

func (*sw) Write(p []byte) (int, error)       { return 0, nil }
func (*sw) WriteString(s string) (int, error) { return 0, nil }

func fprintShapes(w io.Writer, ws []io.Writer, x, y int, b *bytes.Buffer, s *sw) {
	_, _ = io.WriteString(w, fmt.Sprint(x))
	_, _ = io.WriteString(w, fmt.Sprintf("%d", x))
	_, _ = io.WriteString(w, fmt.Sprintln(x, y))
	_, _ = io.WriteString(w, fmt.Sprint())
	_, _ = io.WriteString(ws[0], fmt.Sprint(x))
	_, _ = io.WriteString(ws[1:][0], fmt.Sprint(x))
	_, _ = io.WriteString(w, fmt.Sprintf("%d %d",
		x,
		y))
	_, _ = io.WriteString(w, fmt.Sprintf("%d" /* c */, x+y))
	_, _ = io.WriteString(w, fmt.Sprintf("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa %d", x))
	_, _ = (io.WriteString)(w, fmt.Sprint(x))
	_, _ = b.WriteString(fmt.Sprintf("%d" /* c */, x))
	_, _ = s.WriteString(fmt.Sprint())
	_, _ = ws[0].Write([]byte(fmt.Sprint(x)))
}

func stringWriterShapes(s string, b bytes.Buffer, bs []bytes.Buffer, p *struct{ buf bytes.Buffer }) {
	_, _ = io.WriteString(&b, s)
	_, _ = io.WriteString(&bs[0], s)
	_, _ = io.WriteString(&p.buf, s+"x")
	_, _ = b.Write([]byte(s +
		"x"))
	_, _ = io.WriteString(&b, s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
	_, _ = (io.WriteString)(&b, s)
}
