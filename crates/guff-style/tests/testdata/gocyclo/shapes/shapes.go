// Package shapes holds //gocyclo: directive placements that fzipp/gocyclo
// v0.6.0's own testdata (ignores.go) does not reach.
package shapes

// Doc line first, directive on the second line of the doc group.
//
//gocyclo:ignore
func ignoredSecondLine(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

// Trailing blanks (two spaces and a tab) are trimmed. Keep them: no gofmt.
//gocyclo:ignore  	
func ignoredTrailingSpace(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//gocyclo: ignore
func ignoredInnerSpace(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//gocyclo:ignore this one
func notIgnoredExtraWords(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//gocyclo:IGNORE
func notIgnoredUpperCase(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

/*gocyclo:ignore*/
func notIgnoredBlockComment(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//nolint:gocyclo // not a gocyclo directive; golangci's nolint handles this one
//gocyclo:ignore
func ignoredAfterAnotherDirective(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//gocyclo:ignore

func notIgnoredDetachedComment(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

func notIgnoredTrailingComment(a int) int { //gocyclo:ignore
	if a > 0 {
		return 1
	}
	return 0
}

func notIgnoredDirectiveInBody(a int) int {
	//gocyclo:ignore
	if a > 0 {
		return 1
	}
	return 0
}

type T struct{}

//gocyclo:ignore
func (T) ignoredMethod(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

func (*T) notIgnoredMethod(a int) int {
	if a > 0 && a < 9 {
		return 1
	}
	return 0
}

type G[K comparable, V any] struct{}

//gocyclo:ignore
func (G[K, V]) ignoredGenericMethod(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

func (*G[K, V]) notIgnoredGenericMethod(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//gocyclo:ignore
var ignoredLit = func(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

// The spec doc inside a group is not the GenDecl doc: not ignored.
var (
	//gocyclo:ignore
	notIgnoredGroupedSpec = func(a int) int {
		if a > 0 {
			return 1
		}
		return 0
	}

	notIgnoredGroupedPlain = func() {}
)

// The GenDecl doc covers every literal in the group.
//
//gocyclo:ignore
var (
	ignoredGroupA = func(a int) int {
		if a > 0 {
			return 1
		}
		return 0
	}
	ignoredGroupB = func() {}
)

// Two literals in one spec: both are named after Names[0].
var pairA, pairB = func() {}, func(a int) bool { return a > 0 || a < -9 }

//gocyclo:ignore
var ignoredPairA, ignoredPairB = func() {}, func() {}

//gocyclo:ignore
const notAFuncLit = 1

// A literal that is not the direct value is not measured at all.
var notDirect = []func(){func() {}}

var wrapped = (func(a int) int { return a })

// Non-grouped spec: the doc is the GenDecl's (guff's parser copies it onto the
// spec too; upstream reads decl.Doc).
//gocyclo:ignore
var ignoredSingle, _ = func() {}, 0
