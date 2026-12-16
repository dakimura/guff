package testifylint

// One assertion per way testifylint v1.6.4 words a suggested fix. The json
// printer shows every fix's Message; the golden key does not, so
// `testifylint_fix_messages_match_upstream` asserts them directly.

import (
	"errors"
	"fmt"
	"regexp"
	"testing"

	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/suite"
)

func TestFixMessages(t *testing.T) {
	var b bool
	var x, y int
	arr := []int{1}
	err := errors.New("e")
	sentinel := errors.New("sentinel")

	assert.True(t, b == true)                           // bool-compare: Simplify the assertion
	assert.Equal(t, 0, len(arr))                        // empty: Replace `Equal` with `Empty`
	assert.Equalf(t, 0, len(arr), "m")                  // empty: Replace `Equalf` with `Emptyf`
	assert.Empty(t, len(arr))                           // empty: Remove `len`
	assert.Regexp(t, regexp.MustCompile("a"), "a")      // regexp: Remove `regexp.MustCompile`
	assert.Equal(t, x, 42)                              // expected-actual: Reverse actual and expected values
	assert.Error(t, err, sentinel)                      // error-is-as: Replace `Error` with `ErrorIs`
	assert.Equal(t, x, y, fmt.Sprintf("m %d", 1))       // formatter: Remove `fmt.Sprintf`
	assert.Equal(t, x, y, "")                           // formatter: Remove empty message
	assert.Equalf(t, x, y, "")                          // formatter: Remove empty message and use `Equal`
	assert.Equal(t, x, y, 42)                           // formatter: Introduce "%+v" as the message
}

type SuiteFixMessages struct {
	suite.Suite
}

func (s *SuiteFixMessages) TestFixMessages() {
	var x, y int
	s.T().Parallel()        // suite-broken-parallel: Remove `s.T().Parallel()` call
	s.Assert().Equal(x, y)  // suite-extra-assert-call: Remove `Assert()` call
	assert.Equal(s.T(), x, y) // suite-dont-use-pkg: Replace `assert` with `s`
}

func (s *SuiteFixMessages) helper() { // suite-thelper: Insert `s.T().Helper()`
	s.Equal(1, 2)
}
