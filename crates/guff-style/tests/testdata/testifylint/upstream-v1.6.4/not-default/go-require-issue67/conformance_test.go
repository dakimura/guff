package conformance_test

import (
	"testing"

	"testdata/go-require-issue67/suite"
	"testdata/go-require-issue67/tests"
)

func TestConformance(t *testing.T) {
	cSuite := new(suite.ConformanceTestSuite)
	cSuite.Run(t, tests.ConformanceTests)
}
