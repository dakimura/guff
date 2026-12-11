// Package netx is a module with a dotless path whose name starts with a
// standard-library package (`net`), for depguard v2.3.0's prefix tree and
// exact `$gostd` list. Every import is blank: only the paths matter.
package netx

import (
	_ "fmt"
	_ "net"
	_ "net/http"
	o "os"
	_ "netx/sub"
	_ "netx/x/y"
	_ "netx/x/b/c"
	_ "netx/xy"
	_ "netx/netxx"
	_ "netx/example.com/a"
)

var _ = o.Getpid
