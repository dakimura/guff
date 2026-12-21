package p

import "testing"

type testHelper struct {
	Base
	t *testing.T
}

func TestNothing(t *testing.T) { _ = testHelper{t: t} }
