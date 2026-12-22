// Package dot calls excluded functions by a bare identifier: there is no
// selector, so upstream has no name to look up in the exclusion list.
package dot

import (
	"bytes"
	. "fmt"
)

func Bare(b *bytes.Buffer) {
	Println("x")
	Fprintf(b, "x")
	Sscan("x")
}

func Local() error { return nil }

func Unlisted() {
	Local()
}
