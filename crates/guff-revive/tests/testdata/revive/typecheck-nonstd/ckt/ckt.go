// Package ckt tests context-keys-type.
package ckt

import (
	"context"

	"example.com/ns/sub"
)

// F does things.
func F(ctx context.Context) {
	_ = context.WithValue(ctx, sub.S("a"), 1)
	_ = context.WithValue(ctx, sub.K, 1)
	k := sub.N
	_ = context.WithValue(ctx, k, 1)
	var j int = sub.N
	_ = context.WithValue(ctx, j, 1)
	_ = context.WithValue(ctx, "lit", 1)
	_ = context.WithValue(ctx, len(sub.K), 1)
	_ = context.WithValue(ctx, sub.Int(), 1)
	_ = context.WithValue(ctx, int(sub.N), 1)
	_ = context.WithValue(ctx, sub.N+1, 1)
}
