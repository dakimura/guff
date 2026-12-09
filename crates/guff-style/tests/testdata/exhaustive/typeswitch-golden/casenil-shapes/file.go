// Shapes around exhaustive's -casenil (golangci 2.16.0 case-nil-required)
// beyond the upstream casenil testdata: default cases, multi-expression
// cases, the unchecked interfaces and the comment directives.
package casenilshapes

import "errors"

type I interface{ m() }

type A struct{}

func (A) m() {}

type B struct{}

func (*B) m() {}

type Alias = I

func withDefault(x I) int {
	switch x.(type) {
	case A:
		return 1
	default:
		return 0
	}
}

func onlyDefault(x I) int {
	switch x.(type) {
	default:
		return 0
	}
}

func multiExpr(x I) int {
	switch x.(type) {
	case nil, A:
		return 1
	case *B:
		return 2
	}
	return 0
}

func multiExprMissing(x I) int {
	switch x.(type) {
	case A, *B:
		return 1
	}
	return 0
}

func nilLast(x I) int {
	switch v := x.(type) {
	case A:
		_ = v
		return 1
	case nil:
		return 2
	}
	return 0
}

func viaAlias(x Alias) int {
	switch x.(type) {
	case A, *B:
		return 1
	}
	return 0
}

func emptyIface(x any) int {
	switch x.(type) {
	case int:
		return 1
	}
	return 0
}

func errIface(err error) int {
	switch err.(type) {
	case interface{ Unwrap() error }:
		return 1
	}
	return 0
}

func ignored(x I) int {
	//exhaustive:ignore
	switch x.(type) {
	case A, *B:
		return 1
	}
	return 0
}

func enforced(x I) int {
	//exhaustive:enforce
	switch x.(type) {
	case A, *B:
		return 1
	}
	return 0
}

func enforcedEmpty(x any) int {
	//exhaustive:enforce
	switch x.(type) {
	case int:
		return 1
	}
	return 0
}

func nested(x, y I) int {
	switch x.(type) {
	case A, *B, nil:
		switch y.(type) {
		case A:
			return 1
		}
	}
	return 0
}

var _ = errors.New

// An expression switch, so `check: [switch]` still has something to report
// while the type switches above stay unchecked.
type Dir int

const (
	North Dir = iota
	South
)

func exprSwitch(d Dir) int {
	switch d {
	case North:
		return 1
	}
	return 0
}
