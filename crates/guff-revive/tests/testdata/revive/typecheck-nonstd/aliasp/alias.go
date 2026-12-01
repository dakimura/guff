// Package aliasp aliases imports.
package aliasp

import (
	ctxpkg "context"
	tm "time"

	s "example.com/ns/sub"
)

var fooSecs = s.D
var barSecs tm.Duration = s.D

// F does things.
func F(ctx ctxpkg.Context) {
	_ = string(s.N)
	_ = ctxpkg.WithValue(ctx, s.K, 1)
	_ = ctxpkg.WithValue(ctx, "x", 1)
	type local int
	_ = ctxpkg.WithValue(ctx, local(s.N), 1)
}
