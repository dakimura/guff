package extra

// code.IsInTest: comparisons in a _test.go file are not reported.

func inTest(b bool) {
	_ = maybe(b) == nil
}
