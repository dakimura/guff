// Package traversal pins where errchkjson v0.5.0 looks for JSON calls and how
// it decides whether the returned error is discarded, checked or used.
//
// Every shape below is a branch of upstream's inspect / inspectAssignment /
// jsonFuncCall: a statement (blank), an assignment or var declaration (blank
// or checked), and any other position (the error is used). The argument
// types are kept to the ones whose verdict did not change in v0.5.0 (string
// is safe, float64 is unsafe, chan is unsupported), so this file measures the
// traversal and nothing else.
package traversal

import (
	"encoding/json"
	"io"
)

func use(_ []byte, err error) error { return err }

func useErr(err error) bool { return err != nil }

type hidden struct {
	name string
}

var (
	s  = "x"
	f  = 1.5
	ch = make(chan int)
	h  = hidden{name: "x"}
)

// Package-level var declarations: the error is the second name.
var pkgB, pkgErr = json.Marshal(s)

var _, _ = json.Marshal(f)

var _, pkgErr2 = json.Marshal(ch)

// Statements discard the error.
func statements(enc *json.Encoder) {
	json.Marshal(s)
	json.Marshal(f)
	defer json.Marshal(s)
	go json.MarshalIndent(f, "", " ")
	defer enc.Encode(s)
	go enc.Encode(f)
}

// Assignments: the error goes to `_` or to a variable.
func assignments(enc *json.Encoder) {
	_, _ = json.Marshal(s)
	b, err := json.Marshal(s)
	_, _ = b, err
	_, err = json.Marshal(f)
	_ = err
	err = enc.Encode(s)
	_ = enc.Encode(s)
	_ = enc.Encode(f)
	_ = err
}

// Multi-value assignments: only functions returning just the error fit.
func multiValue(enc *json.Encoder) {
	n, err := 0, enc.Encode(s)
	m, _ := 0, enc.Encode(s)
	_, _ = 0, enc.Encode(f)
	_, _, _ = n, m, err
}

// Var declarations inside a function.
func varDecls(enc *json.Encoder) {
	var b, err = json.Marshal(s)
	var b2, err2 = json.MarshalIndent(s, "", " ")
	var _, _ = json.Marshal(s)
	var _, _ = json.Marshal(f)
	var err3 = enc.Encode(s)
	var _ = enc.Encode(f)
	_, _, _, _, _ = b, err, b2, err2, err3
}

// Any other position uses the error.
func otherPositions(enc *json.Encoder) {
	_ = use(json.Marshal(s))
	_ = use(json.Marshal(f))
	_ = use(json.Marshal(ch))
	_ = useErr(enc.Encode(s))
	if enc.Encode(s) != nil {
		return
	}
	if enc.Encode(f) == nil {
		return
	}
	switch enc.Encode(s) {
	case nil:
	}
	errs := []error{enc.Encode(s), enc.Encode(ch)}
	_ = errs
	if err := enc.Encode(s); err != nil {
		return
	}
}

// A returned error is the caller's, but nested calls and function literals
// in the return statement are still inspected.
func returns(enc *json.Encoder) error {
	return enc.Encode(s)
}

func returnsMarshal() ([]byte, error) {
	return json.Marshal(ch)
}

func returnsNested() error {
	return use(json.Marshal(ch))
}

func returnsFuncLit() func() {
	return func() {
		json.Marshal(s)
		_, _ = json.Marshal(f)
	}
}

func returnsArgFuncLit(enc *json.Encoder) error {
	return enc.Encode(func() string {
		json.Marshal(s)
		return ""
	}())
}

// Type conversions around the call are peeled off.
func conversions(enc *json.Encoder) error {
	_ = error(enc.Encode(s))
	_ = (error)(enc.Encode(f))
	err := error(enc.Encode(s))
	_ = err
	return error(enc.Encode(ch))
}

// Method expressions: the receiver is the first argument.
func methodExpressions(enc *json.Encoder) {
	(*json.Encoder).Encode(enc, s)
	_ = (*json.Encoder).Encode(enc, f)
	err := (*json.Encoder).Encode(enc, s)
	_ = err
	_ = useErr((*json.Encoder).Encode(enc, ch))
}

// A struct without exported fields (report-no-exported).
func noExported(enc *json.Encoder, w io.Writer) {
	json.Marshal(h)
	_, _ = json.Marshal(h)
	b, err := json.Marshal(h)
	_, _ = b, err
	_ = use(json.Marshal(h))
	enc.Encode(h)
	json.NewEncoder(w).Encode(&h)
}

// Nested JSON calls in the arguments of a JSON call.
func nested(enc *json.Encoder) {
	enc.Encode(use(json.Marshal(ch)))
	_, _ = json.Marshal(useErr(enc.Encode(f)))
}
