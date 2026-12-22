// Package addr holds G102 and G303, which read a literal through the variable
// that holds it.
package addr

import (
	"net"
	"os"
)

func listen() {
	a := "\x3a8080"
	_, _ = net.Listen("tcp", a)
	b := "\x30.0.0.0:8080"
	_, _ = net.Listen("tcp", b)
	c := "\u005b::]:8080"
	_, _ = net.Listen("tcp", c)
	d := `\x3a8080`
	_, _ = net.Listen("tcp", d)
	e := "127.0.0.1:8080"
	_, _ = net.Listen("tcp", e)
}

func temp(data []byte) {
	_ = os.WriteFile("\x2ftmp/a", data, 0o600)
	_ = os.WriteFile("/tmp\x2fa", data, 0o600)
	_ = os.WriteFile("/tmp\n/a", data, 0o600)
	_ = os.WriteFile(`\x2ftmp/a`, data, 0o600)
}
