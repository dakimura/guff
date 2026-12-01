package soi_test

import (
	"testing"

	"example.com/ns/soi"
	"example.com/ns/sub"
)

func TestF(t *testing.T) {
	soi.F()
	_ = string(sub.N)
	var y int = sub.N
	_ = string(y)
	t.Log()
}
