package shapes

import (
	"encoding/json"
	"fmt"
	"testing"

	"github.com/stretchr/testify/assert"
)

type JSON string

type yamlAlias = string

func TestEncodedTypeShapes(t *testing.T) {
	var respJSON json.RawMessage // named slice: not hasBytesType
	var bodyJSON JSON            // named string: not hasStringType
	var aliasJSON yamlAlias      // alias of string
	var invalidJSON string       // no negative-word filter upstream
	var confYAML yamlAlias
	var raw []byte
	var x any
	assert.Equal(t, respJSON, x)
	assert.Equal(t, bodyJSON, x)
	assert.Equal(t, aliasJSON, x)
	assert.Equal(t, invalidJSON, x)
	assert.Equal(t, confYAML, x)
	assert.Equal(t, (invalidJSON), x)              // paren ident
	assert.Equal(t, (string(raw)), `{"a": "b"}`)   // paren conversion
	assert.Equal(t, string(raw), `{"a": "b"}`)
	assert.Equal(t, [4]byte{}, x)
	assert.Equal(t, x, fmt.Sprintf(`{"a": "%s"}`, "b"))
	assert.Equal(t, x, (fmt.Sprintf(`{"a": "%s"}`, "b"))) // paren Sprintf
	assert.Equal(t, x, "{\"a\": \"b\", \"padding-padding-padding-padding-padding-padding\": 1}")
	assert.Equal(t, x, "{\"padding-padding-padding-padding-padding-padding-padding-padding\": \"b\"}")
	assert.Error(t, nil, (fmt.Sprintf("x %d", 1)))
	assert.Error(t, nil, fmt.Sprintf("x %d", 1))
}

func TestSelectorShapes(t *testing.T) {
	as := []*assert.Assertions{assert.New(t)}
	assert.New(t).Equalf(1, 2, "%d")
	(as[0]).Equalf(1, 2, "%d")
	as[0].Equalf(1, 2, "%d")
}
