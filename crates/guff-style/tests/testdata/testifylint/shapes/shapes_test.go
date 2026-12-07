package shapes

import (
	"encoding/json"
	"fmt"
	"testing"

	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
	"github.com/stretchr/testify/suite"
)

type payload struct{ Name string }

type fmtr struct{}

func (fmtr) Format(f fmt.State, c rune) {}

type strg struct{ v int }

func (s strg) String() string {
	assert.Equalf(nil, 1, 2, "%s", s)  // recursive String
	assert.Equalf(nil, 1, 2, "%s", &s) // &receiver
	assert.Equalf(nil, 1, 2, "%#s", s) // # flag: no recursion check
	assert.Equalf(nil, 1, 2, "%d", s)
	return ""
}

type errT struct{}

func (e *errT) Error() string {
	assert.Equalf(nil, 1, 2, "%v", e)
	return ""
}

func TestUselessAssertShapes(t *testing.T) {
	var a, b int
	m := map[string]int{}
	assert.True(t, (a == a))       // no unparen upstream
	assert.True(t, a == a)         //
	assert.Equal(t, (a), a)        // `(a)` vs `a` differ as text
	assert.Equal(t, a+b, a + b)    // printed alike
	assert.Equal(t, m["k"], m["k"]) //
	assert.Equal(t, []int{1}, []int{1})
	assert.Equal(t, payload{"x"}, payload{"x"})
	assert.Equal(t, func() int { return 1 }(), func() int { return 1 }())
	assert.Equal(t, a, b)
}

func TestEncodedShapes(t *testing.T) {
	var jsonPayload payload
	var raw []byte
	var x any
	assert.Equal(t, jsonPayload, x)                       // struct named json: not string
	assert.Equal(t, json.RawMessage(raw), x)              // explicit json
	assert.Equal(t, (json.RawMessage)(raw), x)            // paren Fun: not isPkgFnCall
	assert.Equal(t, json.RawMessage(nil), x)              // nil
	assert.Equal(t, json.RawMessage(`{"a": 1}`), payload{}) // type mismatch, still json
	assert.Equal(t, x, `{"a": 1}`)
	assert.Equal(t, x, string(json.RawMessage(raw)))
}

func TestFormatterShapes(t *testing.T) {
	var f fmtr
	var s strg
	args := []any{1, 2}
	assert.Equal(t, 1, 2, (""))           // paren: NodeString does not unquote
	assert.Equal(t, 1, 2, "")             // empty, fix
	assert.Equal(t, 1, 2, "", 3)          // empty, no fix
	assert.Equalf(t, 1, 2, "")            // empty f, fix
	assert.Equalf(t, 1, 2, "", 3)         // empty f, no fix
	assert.Equalf(t, 1, 2, (""))          // paren
	assert.Equalf(t, 1, 2, "%z", f)       // formatter: unknown verb is fine
	assert.Equalf(t, 1, 2, "%#d", f)      // formatter: flags fine
	assert.Equalf(t, 1, 2, "%z", 1)       // unknown verb
	assert.Equalf(t, 1, 2, "%[0]d", 1)    // invalid index
	assert.Equalf(t, 1, 2, "%[-1]d", 1)   // invalid index
	assert.Equalf(t, 1, 2, "%[+1]d", 1)   // ok index
	assert.Equalf(t, 1, 2, "%[2]d", 1)    // out of range
	assert.Equalf(t, 1, 2, "%[1]d %d", 1) // reads arg #2
	assert.Equalf(t, 1, 2, "%*d", 1)      // reads arg #2
	assert.Equalf(t, 1, 2, "%*d", 1, 2)   //
	assert.Equalf(t, 1, 2, "%.*[1]d", 1)  //
	assert.Equalf(t, 1, 2, "%d", args...) // ellipsis
	assert.Equalf(t, 1, 2, "%d %d %d", args...)
	assert.Equalf(t, 1, 2, "%d", 1, args) //
	assert.Equalf(t, 1, 2, "100%%", 1)    // needs 0 args
	assert.Equalf(t, 1, 2, "%v %w", 1, nil)
	assert.Equalf(t, 1, 2, "%s", s)
	assert.Equalf(t, 1, 2, "%s", t.Log)
	assert.Equalf(t, 1, 2, "%p", t.Log)
	assert.Equalf(t, 1, 2, "%T", t.Log)
	assert.Equalf(t, 1, 2, `%d`+"", 1)    // concatenation: not a literal
	assert.Equalf(t, 1, 2, `raw %d`, 1)
	assert.Equalf(t, 1, 2, `raw`, 1)
	assert.Equalf(t, 1, 2, "é%d", 1, 2)
	assert.Equalf(t, 1, 2, "%-+ 0#d", 1)
	assert.Equalf(t, 1, 2, "%[1", 1)
	assert.Equalf(t, 1, 2, "%[x]d", 1)
	assert.Equalf(t, 1, 2, "%3.2", 1)
	require.Equalf(t, 1, 2, "%d")
	assert.Fail(t, ("%d"))
	assert.Fail(t, "%d")
	assert.Fail(t, "\x25d")
	assert.Failf(t, "msg", "%d", 1, 2)
}

func TestGoRequireShapes(t *testing.T) {
	go func() {
		assert.Eventually(t, func() bool {
			require.True(t, true) // inside a testify call's args: pruned
			return true
		}, 0, 0)
		func() {
			require.True(t, true)
		}()
	}()
	assert.Eventually(t, func() bool {
		go func() {
			require.True(t, true)
		}()
		return true
	}, 0, 0)
}

var _ = func(t *testing.T) {
	go func() {
		require.True(t, true) // package-level: no FuncDecl above
	}()
	t.Run("", func(t *testing.T) {
		require.True(t, true)
	})
}

func helper(t *testing.T) {
	go func() {
		require.True(t, true) // inside a non-test FuncDecl
	}()
}

type ValSuite struct{ suite.Suite }

func TestValSuite(t *testing.T) { suite.Run(t, new(ValSuite)) }

func (s ValSuite) SetupTest() int        { return 0 }
func (s *ValSuite) TearDownTest() int    { return 0 }
func (s ValSuite) TestA(t *testing.T)    {}
func (s *ValSuite) TestB(t *testing.T)   {}
func (s ValSuite) TestC() {
	s.Equal(1, 1)
}
