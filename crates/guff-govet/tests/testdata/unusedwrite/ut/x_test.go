package ut_test

import "testing"

type X struct{ G int }

func TestX(t *testing.T) {
	var x X
	x.G = 3
}
