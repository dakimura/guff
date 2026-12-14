package p

// a_test.go sorts before b.go by path, but the test variant lists it after
// every non-test file, so neither of these is among the three survivors.
func aTestOne() int { return 1 } //nolint:errcheck

func aTestTwo() int { return 2 } //nolint:errcheck
