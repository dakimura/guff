// Package types pins errchkjson v0.5.0's type verdicts (jsonSafeArg /
// jsonSafe / jsonSafeStruct / jsonSafeMapKey for encoding/json) on shapes the
// upstream testdata does not spell out: aliases of pointer types (upstream
// peels a pointer with `t.(*types.Pointer)`, which does not see through an
// alias, so the pointee is not addressable), methods whose signature does not
// match the marshaler interfaces, pointer receiver marshalers reached through
// fields, map keys of every kind, zero-length arrays and recursion.
//
// Every call discards the error so that the verdict is visible under the
// default settings (omit-safe): "is not checked" alone means safe.
package types

import "encoding/json"

type T struct{ A int }

// P is an alias of a pointer type: the argument is not peeled.
type P = *T

type prj struct{ A int }

func (*prj) MarshalJSON() ([]byte, error) { return nil, nil }

// PR is an alias of a pointer to a type with a pointer receiver marshaler.
type PR = *prj

// AR is an alias of that type.
type AR = prj

type F = float64

type withAlias struct {
	X PR
	Y AR
}

type inner struct{ F float64 }

// outerPtr promotes an unsafe field through an embedded pointer of an
// unexported type: only the second pass sees it.
type outerPtr struct{ *inner }

type named struct {
	A int
	B int `json:"b,omitempty"`
	C int `json:"-,"`
}

// hidden: two fields with the same JSON name at the same depth hide each
// other, neither is encoded.
type hidden struct {
	A int     `json:"x"`
	B float64 `json:"x"`
}

// deep: the promoted F is hidden by the shallower F.
type deep struct {
	inner
	F int
}

type textKey int

func (textKey) MarshalText() ([]byte, error) { return nil, nil }

type ptrTextKey int

func (*ptrTextKey) MarshalText() ([]byte, error) { return nil, nil }

// wrongSig has a MarshalJSON that does not implement json.Marshaler.
type wrongSig struct{ A int }

func (wrongSig) MarshalJSON() []byte { return nil }

type appender struct{ A int }

func (appender) AppendText(b []byte) ([]byte, error) { return b, nil }

type marshalerIface interface{ MarshalJSON() ([]byte, error) }

type node struct {
	Next *node
}

type tree map[string]tree

type list []list

type ptrSelf *ptrSelf

type a struct{ B *b }

type b struct{ A []a }

func Aliases() {
	var p P
	_, _ = json.Marshal(p)
	var pr PR
	_, _ = json.Marshal(pr)
	var ar AR
	_, _ = json.Marshal(ar)
	_, _ = json.Marshal(&ar)
	_, _ = json.Marshal(withAlias{})
	_, _ = json.Marshal(&withAlias{})
	var fl F
	_, _ = json.Marshal(fl)
}

func Fields() {
	_, _ = json.Marshal(outerPtr{})
	_, _ = json.Marshal(named{})
	_, _ = json.Marshal(hidden{})
	_, _ = json.Marshal(deep{})
	_, _ = json.Marshal(struct{ A [0]func() }{})
	_, _ = json.Marshal(struct {
		A float64
		B chan int
	}{})
}

func MapKeys() {
	_, _ = json.Marshal(map[textKey]int{})
	_, _ = json.Marshal(map[ptrTextKey]int{})
	_, _ = json.Marshal(map[bool]int{})
	_, _ = json.Marshal(map[[2]int]int{})
	_, _ = json.Marshal(map[*int]int{})
	_, _ = json.Marshal(map[any]chan int{})
	_, _ = json.Marshal(map[bool]float64{})
	_, _ = json.Marshal(map[appender]int{})
}

func Methods() {
	_, _ = json.Marshal(wrongSig{})
	_, _ = json.Marshal(appender{})
	_, _ = json.Marshal([]marshalerIface{})
	_, _ = json.Marshal([0]chan int{})
	_, _ = json.Marshal([0]float64{})
	_, _ = json.Marshal([1]prj{})
	_, _ = json.Marshal([]prj{})
	_, _ = json.Marshal(map[string]prj{})
}

func Recursion() {
	_, _ = json.Marshal(node{})
	_, _ = json.Marshal(tree{})
	_, _ = json.Marshal(list{})
	var ps ptrSelf
	_, _ = json.Marshal(ps)
	_, _ = json.Marshal(a{})
	_, _ = json.Marshal(struct{ N node }{})
}

func Basics() {
	var e error
	_, _ = json.Marshal(e)
	_, _ = json.Marshal(nil)
	_, _ = json.Marshal(1.5)
	_, _ = json.Marshal("s")
	_, _ = json.Marshal(complex(1, 2))
}
