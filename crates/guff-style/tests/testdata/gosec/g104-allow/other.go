package p

import (
	"bytes"
	mrand "crypto/rand"
	"fmt"
	. "fmt"
	rand "math/rand/v2"
	. "os"
)

var otherFile bytes.Buffer

type reader struct{}

func (reader) Unsetenv(string) error { return nil }

func newOther() *bytes.Buffer { return nil }

func fnVar2() (int, error) { return 0, nil }

func other(p []byte) {
	fmt.Println()
	fmt.Fscanf(nil, "")
	fmt.Sscan("")
	Println()
	Unsetenv("")
	mrand.Read(nil)
	_ = rand.Int()
	sameFile.Write(nil)
	otherFile.Write(nil)
	newBuf().Write(nil)
	newOther().Write(nil)
	var os reader
	os.Unsetenv("")
}
