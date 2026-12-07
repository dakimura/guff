package suite

import (
	"flag"
	"sync"
	"testing"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
)

var matchMethod = flag.String("testify.m", "", "regular expression to select tests of the testify suite to run")

type Suite struct {
	*assert.Assertions
	mu      sync.RWMutex
	require *require.Assertions
	t       *testing.T
	s       TestingSuite
}

func (suite *Suite) T() *testing.T {
	panic("stub")
}
func (suite *Suite) SetT(t *testing.T) {
	panic("stub")
}
func (suite *Suite) SetS(s TestingSuite) {
	panic("stub")
}
func (suite *Suite) Require() *require.Assertions {
	panic("stub")
}
func (suite *Suite) Assert() *assert.Assertions {
	panic("stub")
}
func recoverAndFailOnPanic(t *testing.T) {
	panic("stub")
}
func failOnPanic(t *testing.T, r interface{}) {
	panic("stub")
}
func (suite *Suite) Run(name string, subtest func()) bool {
	panic("stub")
}

type test = struct {
	name string
	run  func(t *testing.T)
}

func Run(t *testing.T, suite TestingSuite) {
	panic("stub")
}
func runTests(t *testing.T, tests []test) {
	panic("stub")
}
