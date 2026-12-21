// Calls both preferFprint and preferStringWriter rewrite: golangci-lint keeps
// both findings and drops every gocritic fix in the file (the edits overlap).
package wrapperfunc

import (
	"bytes"
	"fmt"
	"io"
	"os"
)

type sw2 struct{}

func (*sw2) Write(p []byte) (int, error)       { return 0, nil }
func (*sw2) WriteString(s string) (int, error) { return 0, nil }

func fprintOverlap(x, y int, b *bytes.Buffer, s *sw2, buf bytes.Buffer, str string) {
	_, _ = b.Write([]byte(fmt.Sprintf("%d %d",
		x, y)))
	_, _ = s.Write([]byte(fmt.Sprintf("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa %d", x)))
	_, _ = io.WriteString(&buf, fmt.Sprint(str))
	_, _ = io.WriteString(os.Stdout, fmt.Sprint(x+y, x*y))
}
