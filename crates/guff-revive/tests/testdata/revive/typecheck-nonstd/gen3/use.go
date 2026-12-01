// Package gen3 uses names from a generated file.
package gen3

import (
	"context"
	"time"
)

var fooSecs = GenD
var barSecs time.Duration = GenD

// F does things.
func F(ctx context.Context) {
	_ = string(GenN)
	var y int = GenN
	_ = string(y)
	_ = context.WithValue(ctx, GenN, 1)
}
