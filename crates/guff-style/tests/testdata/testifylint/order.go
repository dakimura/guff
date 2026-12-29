// Eight findings of one check. Upstream ranges over a map to report them; guff
// must return them in the order they stand here (`findings_come_in_source_order`).
package testifylint

import (
	"errors"
	"testing"

	"github.com/stretchr/testify/assert"
)

func errf() error { return errors.New("x") }

func TestA(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestB(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestC(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestD(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestE(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestF(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestG(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}

func TestH(t *testing.T) {
	assert.NoError(t, errf())
	errf()
}
