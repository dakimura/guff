package twins_test

import "testing"

func lone(a, b int) int { return a + 1 }

// extra has a twin in ext_other_test.go (same package clause): not reported.
func extra(a, b int) int { return a + 1 }

func TestX(t *testing.T) {
	_ = lone(1, 2) + lone(3, 4) + extra(1, 2) + extra(3, 4)
}
