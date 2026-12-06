package testifylint

import (
	"errors"
	"testing"

	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
)

func errf() error { return errors.New("x") }

// require-error does not record the calls inside an assertion's arguments
// (upstream's walk returns `testifyCall == nil` and prunes the subtree), so
// the assertion below is the last call of the function and is not reported.
func TestPruneLastAssertion(t *testing.T) {
	assert.NoError(t, errf())
}

// The same assertion followed by a call that sits deeper in the tree than the
// assertion did (inside a composite literal): the walk has left the pruned
// subtree, so the call is recorded and the assertion is reported.
func TestPruneThenDeeperCall(t *testing.T) {
	assert.NoError(t, errf())
	_ = []error{errf()}
}

// A plain call after the assertion, at the same depth.
func TestPruneThenSiblingCall(t *testing.T) {
	assert.Error(t, errf())
	errf()
}

// An assertion inside another assertion's arguments: require-error skips it
// with the rest of the pruned subtree; the outer one is the last call.
func TestPruneNestedAssertion(t *testing.T) {
	assert.NoError(t, func() error {
		assert.NoError(t, errf())
		errf()
		return nil
	}())
}

// go-require still sees an assertion that require-error pruned.
func TestPruneNestedGoroutine(t *testing.T) {
	assert.NoError(t, func() error {
		go func() {
			require.NoError(t, errf())
		}()
		return nil
	}())
	errf()
}
