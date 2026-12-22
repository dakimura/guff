package a_test

import (
	"testing"

	"example.com/b"
	"example.com/t"
)

// t's own test imports b too, so b's facts also exist one import further away.
func TestX(*testing.T) {
	t.T()
	b.Logf("%d", "x")
	b.Pure(1)
}
