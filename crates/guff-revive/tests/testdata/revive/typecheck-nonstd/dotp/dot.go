// Package dotp dot-imports.
package dotp

import (
	"context"
	. "time"

	. "example.com/ns/sub"
)

var fooSecs = D
var barSecs = Second

// F does things.
func F(ctx context.Context) {
	_ = string(N)
	_ = context.WithValue(ctx, K, 1)
	_ = context.WithValue(ctx, "x", 1)
}
