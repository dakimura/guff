package v191

// go-errorlint v1.9.1: the suggested fixes for a type switch and a value switch
// on an error. Both are printed with `printer.Fprint` and an empty FileSet, so
// the source's line breaks and comments do not survive; a case body that uses
// the type switch's binding is renamed by object, on a copy of the AST.

import (
	"fmt"
	"io"
)

type nameHolder struct{ e error }

func use(...any) {}

// Several types in one clause: the binding keeps the interface type there, and
// the clause is renamed after its *first* type.
func multiTypeClause(err error) {
	switch e := err.(type) {
	case *PtrErr, ValErr:
		use("ptr or val", e)
	case *MyErr:
		use("my", e)
	default:
		use("other", e)
	}
}

// Three types share the binding's name: e, e1, e2.
func threeTypes(err error) {
	switch e := err.(type) {
	case *PtrErr:
		use(e)
	case ValErr:
		use(e)
	case *MyErr:
		use(e)
	}
}

// `case nil` first: it has no variable of its own.
func bindingNilFirst(err error) {
	switch e := err.(type) {
	case nil:
		use(e)
	case *PtrErr:
		use(e)
	}
}

// A nil case between two types does not take a number.
func noBindingNilBetween(err error) int {
	switch err.(type) {
	case *PtrErr:
		return 1
	case nil:
		return 2
	case ValErr, *MyErr:
		return 3
	}
	return 0
}

// Field keys, selectors and a shadowing variable keep their names; only the
// uses of the binding are renamed.
func renameByObject(err error) {
	switch e := err.(type) {
	case *PtrErr:
		use(e)
	case ValErr:
		h := nameHolder{e: e}
		use(h.e)
		{
			e := 3
			use(e)
		}
		func() {
			use(e)
		}()
	}
}

// The body spans several lines, has comments and blank lines.
func multiLineBody(err error) string {
	switch e := err.(type) {
	case *PtrErr:
		// a comment that is not printed
		s := fmt.Sprintf("%v %v",
			e,
			1)

		return s
	case ValErr:
		parts := []string{
			"a",
			fmt.Sprint(e),
		}
		return parts[0] // trailing comment
	}
	return ""
}

// `switch err := err.(type)` would rewrite to `errors.As(err, &err)`: no fix.
func sameName(err error) {
	switch err := err.(type) {
	case *PtrErr:
		use(err)
	}
}

// A selector as the switched expression.
func selectorSubject(w wrap) {
	switch inner := w.inner.(type) {
	case *PtrErr:
		use(inner)
	case ValErr:
		use(inner)
	}
}

// A parenthesized switched expression.
func parenSubject(err error) {
	switch (err).(type) {
	case *PtrErr:
		use(1)
	}
}

// The init statement is dropped by the type-switch rewrite.
func typeSwitchInit(err error) {
	switch x := 1; err.(type) {
	case *PtrErr:
		use(x)
	}
}

// The value switch keeps its init statement; `nil` becomes `== nil`.
func valueSwitchInit() {
	switch e := get(); e {
	case nil, ErrS:
		use(1)
	case io.EOF:
		use(2, e)
	default:
		use(3)
	}
}

// A value switch with a multi-line case list.
func valueSwitchMultiLine(err error) {
	switch err {
	case ErrS,
		ErrT:
		use(1)

	case io.ErrUnexpectedEOF:
		// comment
		use(2)
	}
}
