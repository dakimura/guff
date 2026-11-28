package testonly

import (
	"sort"
	"testing"
)

func TestF(t *testing.T) {
	sort.Slice(1, func(i, j int) bool { return false })
}
