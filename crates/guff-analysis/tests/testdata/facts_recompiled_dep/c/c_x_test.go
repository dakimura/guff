package c_test

import (
	"testing"

	"example.com/d"
)

func TestX(*testing.T) {
	d.Logf("%d", "x")
	d.Pure(1)
}
