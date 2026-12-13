// Shapes of the encoding/json/v2 struct checks (errchkjson v0.5.0
// jsonSafeStructV2, collectFieldsV2, checkJSONTagV2) that the upstream
// jsonv2 testdata does not reach: version errors nested in maps, slices and
// pointers, the version-specific variants of the fallback and unexported
// method checks, MarshalEncode's demotion of a version error, and
// byte-escaped JSON object names.
package structs

import (
	"bytes"
	stdjson "encoding/json"
	"encoding/json/jsontext"
	json "encoding/json/v2"
	"time"
)

type withMethods struct{ A int }

func (withMethods) MarshalJSON() ([]byte, error) { return nil, nil }

type isZeroOnly struct{ A int }

func (isZeroOnly) IsZero() bool { return false }

// Rejected by Go 1.27 only (format), safe for Go 1.26.
type goOnly127 struct {
	T time.Time `json:",format:RFC3339"`
}

// Rejected by Go 1.26 only (`-` name), safe for Go 1.27.
type goOnly126 struct {
	A int `json:"-,omitempty"`
}

// Rejected by Go 1.27 (format), unsafe float for Go 1.26.
type goOnly127Float struct {
	T time.Time `json:",format:RFC3339"`
	F float64
}

// Two fallbacks for Go 1.26 only (inline), one for Go 1.27 (embed).
type twoFallbacks126 struct {
	M map[string]any `json:",inline"`
	N map[string]any `json:",inline"`
}

type twoFallbacksMixed struct {
	M map[string]any `json:",inline"`
	N map[string]any `json:",embed"`
}

type twoValues126 struct {
	M jsontext.Value `json:",inline"`
	N jsontext.Value `json:",inline"`
}

type twoValuesMixed struct {
	M jsontext.Value `json:",inline"`
	N jsontext.Value `json:",embed"`
}

type twoFallbacksBoth struct {
	M map[string]any `json:",inline,embed"`
	N map[string]any `json:",inline,embed"`
}

// An embedded struct of an unexported type with methods, regular field for
// one version only.
type unexportedRegular126 struct {
	withMethods `json:",embed"`
}

type unexportedRegular127 struct {
	withMethods `json:",inline"`
}

type unexportedOmitzero struct {
	isZeroOnly `json:"z,omitzero"`
}

type unexportedNoOmitzero struct {
	isZeroOnly `json:"z"`
}

// time.Duration with a valid Go 1.26 format.
type durationFormat struct {
	D time.Duration `json:",format:units"`
}

type durationBadFormat struct {
	D time.Duration `json:",format:RFC3339"`
}

type durationPtrFormat struct {
	D **time.Duration `json:",format:sec"`
}

type selfPtr *selfPtr

type selfPtrFormat struct {
	P selfPtr `json:",format:base64"`
}

type selfPtrString struct {
	P selfPtr `json:",string"`
}

// Byte-escaped JSON object names (the tag is decoded byte-exactly).
type escapedNames struct {
	A int "json:\"\\xc3\\xa9\""
	B int "json:\"\u00e9\""
}

type escapedInvalid struct {
	A int "json:\"\\xff\""
	B int "json:\"\\xfe\""
}

// Byte escapes inside single-quoted options, values and names decode to
// single bytes as well.
type quotedByteOption struct {
	A int `json:",'\\xff'"`
}

type quotedByteFormat struct {
	T time.Time `json:",format:'\\xff'"`
}

type quotedByteName struct {
	A int `json:"'\\xff'"`
	B int `json:"ÿ"`
}

// strings.ToLower maps U+0130 to a plain i.
type dottedCapitalI struct {
	A int `json:",İnline"`
}

type quotedComma struct {
	A int `json:"'a,b'"`
}

type quotedFormat struct {
	T time.Time `json:",format:'2006-01-02, 15:04'"`
}

type promoted struct {
	goOnly127
	X int
}

type promotedPtr struct {
	*goOnly126
	X int
}

type deep struct {
	P promoted
	Q []goOnly126
}

func Structs() {
	var buf bytes.Buffer
	enc := jsontext.NewEncoder(&buf)

	_, _ = json.Marshal(goOnly127{})
	_, _ = json.Marshal(goOnly126{})
	_, _ = json.Marshal(goOnly127Float{})
	_, _ = json.Marshal(map[string]goOnly127{})
	_, _ = json.Marshal(map[float64]goOnly126{})
	_, _ = json.Marshal([]goOnly127Float{})
	_, _ = json.Marshal(&goOnly126{})
	_, _ = json.Marshal(struct {
		A goOnly127
		B goOnly126
	}{})
	_, _ = json.Marshal(struct {
		A goOnly126
		B float64
	}{})
	_, _ = json.Marshal(twoFallbacks126{})
	_, _ = json.Marshal(twoFallbacksMixed{})
	_, _ = json.Marshal(twoFallbacksBoth{})
	_, _ = json.Marshal(twoValues126{})
	_, _ = json.Marshal(twoValuesMixed{})
	_, _ = json.Marshal(map[int]goOnly126{})
	_, _ = json.Marshal(map[int]goOnly127{})
	_, _ = json.Marshal([]goOnly126{})
	_, _ = json.Marshal(struct {
		A goOnly127
		B goOnly126
		C int
	}{})
	_, _ = json.Marshal(unexportedRegular126{})
	_, _ = json.Marshal(unexportedRegular127{})
	_, _ = json.Marshal(unexportedOmitzero{})
	_, _ = json.Marshal(unexportedNoOmitzero{})
	_, _ = json.Marshal(durationFormat{})
	_, _ = json.Marshal(durationBadFormat{})
	_, _ = json.Marshal(durationPtrFormat{})
	_, _ = json.Marshal(selfPtrFormat{})
	_, _ = json.Marshal(selfPtrString{})
	_, _ = json.Marshal(escapedNames{})
	_, _ = json.Marshal(escapedInvalid{})
	_, _ = json.Marshal(quotedByteOption{})
	_, _ = json.Marshal(quotedByteFormat{})
	_, _ = json.Marshal(quotedByteName{})
	_, _ = json.Marshal(dottedCapitalI{})
	_, _ = json.Marshal(quotedComma{})
	_, _ = json.Marshal(quotedFormat{})
	_, _ = json.Marshal(promoted{})
	_, _ = json.Marshal(promotedPtr{})
	_, _ = json.Marshal(deep{})

	_ = json.MarshalEncode(enc, goOnly127{})
	_ = json.MarshalEncode(enc, goOnly126{})
	_ = json.MarshalEncode(enc, twoFallbacksBoth{})
	_ = json.MarshalEncode(enc, twoValues126{})
	_ = json.MarshalWrite(&buf, goOnly127Float{})

	b, err := json.Marshal(goOnly127{})
	_, _ = b, err
	b, err = json.Marshal(durationFormat{})
	_, _ = b, err
}

// encoding/json compares the decoded names byte-wise as well: `\xff` and
// `\u00ff` are different names, `\xc3\xa9` and `\u00e9` the same.
type latinV1 struct {
	A float64 "json:\"\\xff\""
	B int     "json:\"\u00ff\""
}

type sameV1 struct {
	A float64 "json:\"\\xc3\\xa9\""
	B int     "json:\"\u00e9\""
}

func V1Names() {
	_, _ = stdjson.Marshal(latinV1{})
	_, _ = stdjson.Marshal(sameV1{})
}
