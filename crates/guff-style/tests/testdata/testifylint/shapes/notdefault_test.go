package shapes

import (
	"fmt"
	"testing"
	"time"

	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
)

// hasBoolType is `TypeOf(e).(*types.Basic)`: neither the underlying type nor
// through an alias.
type aliasBool = bool

type namedBool bool

type aliasNamedBool = namedBool

func TestBoolTypeShapes(t *testing.T) {
	var ab aliasBool
	var nb namedBool
	var anb aliasNamedBool
	var b bool

	assert.Equal(t, true, ab)
	assert.Exactly(t, true, ab)
	assert.Exactly(t, false, ab)
	assert.NotEqual(t, true, ab)
	assert.True(t, ab == true)
	assert.False(t, !ab)

	assert.Equal(t, true, nb)
	assert.Exactly(t, true, nb)
	assert.Exactly(t, false, anb)
	assert.Equal(t, false, anb)
	assert.True(t, anb != false)
	assert.True(t, bool(!nb))

	assert.Exactly(t, true, b)
	assert.Exactly(t, false, b == b)
	assert.Equal(t, true, bool(nb))
	assert.Exactly(t, true, bool(nb))
	assert.Exactly(t, true, (b))
}

// NewCallMeta takes any selection whose object belongs to package assert or
// require: methods of *assert.CollectT and the TestingT interfaces, method
// expressions, not only (*Assertions).Fn.
func TestCollectAndTestingTShapes(t *testing.T) {
	err := fmt.Errorf("x")
	assert.EventuallyWithT(t, func(c *assert.CollectT) {
		c.Errorf("failed: %v", err)
		c.Errorf(fmt.Sprintf("failed: %v", err))
		c.Errorf("failed: %v")
		c.Errorf("")
		c.Errorf("%d", "s")
		c.FailNow()
		(*assert.CollectT).Errorf(c, "a %s")
		(*assert.CollectT).Errorf(c, fmt.Sprintf("a %s", "b"))
		assert.Equal(c, true, err == nil)
		require.Errorf(c, err, "x %d", "y")
	}, time.Second, time.Millisecond)

	var tt assert.TestingT = t
	tt.Errorf("plain %d")
	tt.Errorf(fmt.Sprintf("a %d", 1))
	tt.Errorf("")
	tt.Errorf("failed: %v", err) // error-is-as: not *CollectT
	c2 := &assert.CollectT{}
	c2.Errorf("failed: %v", err)
	(*assert.CollectT).Errorf(c2, "failed: %v", err)

	var rt require.TestingT = t
	rt.Errorf("plain %d")
	rt.Errorf(fmt.Sprintf("a %d", 1))
	rt.FailNow()

	(*assert.Assertions).Equal(assert.New(t), true, err == nil)
	(*assert.Assertions).Equalf(assert.New(t), 1, 2, fmt.Sprintf("x %d", 1))
}

// formatter.require-f-funcs: unwrap fmt.Sprintf and rename together, and the
// plain string message renames too.
func TestRequireFShapes(t *testing.T) {
	a := assert.New(t)
	assert.Equal(t, 1, 2, fmt.Sprintf("x %d", 1))
	assert.Equal(t, 1, 2, fmt.Sprintf("x %d", 1), "extra")
	assert.Equal(t, 1, 2, "msg")
	assert.Equal(t, 1, 2, "msg %d", 1)
	a.Equal(1, 2, fmt.Sprintf("x %d", 1))
	a.True(false, "msg")
	require.NoError(t, nil, fmt.Sprintf("x %s", "y"))
	assert.Fail(t, "a %s")
	assert.FailNow(t, "x", fmt.Sprintf("x %d", 1))

	// formatter.require-string-msg: a non-string msg, alone or followed by args.
	n := 42
	assert.Equal(t, 1, 2, n)
	assert.Equal(t, 1, 2, (n + 1))
	assert.Equal(t, 1, 2, []int{1,
		2})
	a.Equal(1, 2, n)
	assert.Equal(t, 1, 2, n, "x")
}
