package t

import (
	"testing"

	"example.com/b"
)

func TestT(*testing.T) { b.Logf("%s", 1) }
