package cg

import "testing"

func TestAdd(t *testing.T) { _ = Add(1, 2) + Other(3, 4) + Whole(5, 6) + 1234 } //nolint:lll

func TestUnused(t *testing.T) {} //nolint:lll // unused test
