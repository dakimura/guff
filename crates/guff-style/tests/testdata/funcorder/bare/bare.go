package bare

// funcorder v0.6.1 (golangci-lint 2.16.0): the bare names `New` and `Must`
// are constructors too (`len(name) >= len(prefix)`; v0.6.0 had `>`).

// Value result, struct declared later: reported.
func New() Foo {
	return Foo{}
}

// Pointer result, struct declared later: reported.
func Must() *Bar {
	return &Bar{}
}

// Prefixed names were constructors before v0.6.1 as well.
func NewFoo() *Foo {
	return &Foo{}
}

func Mustard() Bar {
	return Bar{}
}

// Unexported: never a constructor.
func newer() Foo {
	return Foo{}
}

type Foo struct{}

type Bar struct{}

func (b Bar) Do() {}

type Baz struct{}

func (b Baz) Do() {}

// After a struct method: "should be placed before struct method".
func NewBaz() Baz {
	return Baz{}
}

type Qux struct{}

// After the struct and before its methods: fine.
func NewQux() Qux {
	return Qux{}
}

func (q Qux) Do() {}

var _ = newer
