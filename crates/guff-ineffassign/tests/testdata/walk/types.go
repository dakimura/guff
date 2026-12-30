package walk

// Which types and declarations the walk reaches, and which statements may
// panic (and so, under a defer, read the named results).

type two[A, B any] struct{}

type elem struct{ f int }

func pick[A, B any](n int) int { return n }

func goUnderDefer(f func(int)) (r int) {
	defer func() { recover() }()
	r = 1 // not flagged: the go statement's call may panic
	go f(0)
	r = 2
	return
}

func goNoDefer(f func(int)) (r int) {
	r = 1 // flagged
	go f(0)
	r = 2
	return
}

func deferUnderDefer(f func(int)) (r int) {
	defer func() { recover() }()
	r = 1 // flagged: a deferred call is not a call here
	defer f(0)
	r = 2
	return
}

func compositeArrayLen() {
	a := [3]int{}
	a = [3]int{1} // not flagged: the literal's type uses a
	_ = [len(a)]int{}
}

func compositeTypeMayPanic() (r int) {
	defer func() { recover() }()
	r = 1 // not flagged: the walk meets *elem as a dereference
	_ = []*elem{}
	r = 2 // flagged: no pointer in the type
	_ = []elem{}
	r = 3
	return
}

func conversionType() {
	a := [3]int{}
	a = [3]int{1} // not flagged
	_ = [len(a)]int(make([]int, 3))
}

func assertedType(v any) {
	a := [3]int{}
	a = [3]int{1} // not flagged
	_ = v.([len(a)]int)
}

func caseType(v any) {
	a := [3]int{}
	a = [3]int{1} // not flagged
	switch v.(type) {
	case [len(a)]int:
	}
}

func typeArgument() {
	a := [3]int{}
	a = [3]int{1} // not flagged
	_ = two[int, [len(a)]int]{}
}

func funcTypeArgument() {
	a := [3]int{}
	a = [3]int{1} // not flagged
	_ = pick[int, [len(a)]int](1)
}

func literalParamType() {
	a := [3]int{}
	a = [3]int{1} // not flagged: a escapes into the literal
	_ = func(x [len(a)]int) {}
}

func varDeclType() {
	a := [3]int{}
	a = [3]int{1} // flagged: a var's declared type is not walked
	var x [len(a)]int
	_ = x
}

func constDecl() {
	a := [3]int{}
	a = [3]int{1} // flagged: constant declarations are not walked
	const n = len(a)
	_ = n
}

func typeDecl() {
	a := [3]int{}
	a = [3]int{1} // flagged: nor are type declarations
	type t [len(a)]int
	_ = t{}
}

// Package-level variables of this file have an object, and escape only once
// their declaration has been walked. A function above it is checked as if the
// variable were a local.

func usesLater() {
	later = 1 // flagged: overwritten in the same block
	later = 2
}

func usesLaterOnce() {
	later = 3 // not flagged: it has escaped by the time it is checked
}

func fieldKeyNamesLater() {
	later = 4 // flagged: a key is only looked up among the names declared so far
	_ = keyed{later: 1}
	later = 5
}

type keyed struct{ later int }

var later int

func usesLaterAfter() {
	later = 6 // not flagged: it already escaped
	later = 7
}

func fieldKeyNamesLocal() {
	later := 1
	_ = later
	later = 2 // not flagged: go/parser binds the field key to it
	_ = keyed{later: 1}
}

func fieldKeyInClosure() {
	later := 1
	_ = later
	f := func() { _ = keyed{later: 1} }
	later = 2 // not flagged: the field key binds to it inside the closure
	f()
}
