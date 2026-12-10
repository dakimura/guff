package p

import (
	"crypto/tls"
	"net"
)

type hostAddr string

const (
	anyAddr               = "0.0.0.0:80"
	v6AnyAddr             = "[::]:443"
	wildcardDots          = "0a0b0c0:1"
	loopback              = "127.0.0.1:80"
	typedAny     hostAddr = ":9000"
)

var pkgVarAddr = "0.0.0.0:1"

func host() string { return "0.0.0.0" }

func bind(port string, cfg *tls.Config) {
	_, _ = net.Listen("tcp", "0.0.0.0:80")         // literal
	_, _ = net.Listen("tcp", "[::]:8080")          // [::] is new in v2.30.0
	_, _ = net.Listen("tcp", ":"+port)             // leading operand of +
	_, _ = net.Listen("tcp", ("0.0.0.0:1"))        // parenthesized
	_, _ = net.Listen("tcp", ("0.0.0.0" + port))   // parenthesized +
	_, _ = net.Listen("tcp", "0a0b0c0:1")          // dots are no longer wildcards
	_, _ = net.Listen("tcp", wildcardDots)         // same, through a constant
	_, _ = net.Listen("tcp", anyAddr)              // named constant
	_, _ = net.Listen("tcp", v6AnyAddr)            // named constant, [::]
	_, _ = net.Listen("tcp", loopback)             // not all interfaces
	_, _ = net.Listen("tcp", string(typedAny))     // typed constant converted
	_, _ = net.Listen("tcp", ":"+"80")             // constant expression
	_, _ = net.Listen("tcp", "127.0.0.1"+":"+port) // leading operand is a constant +
	_, _ = net.Listen("tcp", pkgVarAddr)           // package var with a literal
	_, _ = tls.Listen("tcp", "[::]:8443", cfg)     // crypto/tls
	_, _ = tls.Listen("tcp", loopback, cfg)        // crypto/tls, not all interfaces
	_, _ = net.Listen("tcp", anyAddr+port)         // leading operand is a named constant
	_, _ = net.Listen("tcp", (":"+port)+"/x")      // parenthesized + inside +

	local := "0.0.0.0:2"
	_, _ = net.Listen("tcp", local) // local var with a literal

	prefix := "0.0.0.0"
	_, _ = net.Listen("tcp", prefix+":3") // leading ident resolves to its literal

	computed := host() + ":4"
	_, _ = net.Listen("tcp", computed) // not resolvable

	_, _ = net.Listen("tcp", host()+":5") // leading call: not resolvable

	joined := "0.0.0.0" + ":6"
	_, _ = net.Listen("tcp", joined) // var initialized with a constant expression
}
