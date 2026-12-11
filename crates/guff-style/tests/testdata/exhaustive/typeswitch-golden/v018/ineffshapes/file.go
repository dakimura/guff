// Shapes for exhaustive v0.18's checkTypeSwitchIneff that the upstream
// testdata does not spell out: nil after an interface case, the switch on
// `error` and on the empty interface (not checked for missing cases, still
// checked for order), directives and exclude patterns, parenthesized and
// qualified case expressions, aliases, generic instances, type parameters as
// the later case, and the B -> A, C -> A, C -> B chain.
package ineffshapes

import (
	"fmt"
	"io"
)

type M interface{ m() }
type N interface{ n() }
type MN interface {
	M
	n()
}

type T struct{}

func (T) m() {}
func (T) n() {}

type P struct{}

func (*P) m() {}

type G[X any] struct{}

func (G[X]) m() {}

type AliasM = M
type AliasT = T

type Excluded interface{ m() }

type myErr struct{}

func (myErr) Error() string { return "" }

type E = error

func nilAfterAny(x M) {
	switch x.(type) {
	case any:
	case nil:
	}
}

func nilAfterM(x M) {
	switch x.(type) {
	case M:
	case nil:
	}
}

func onError(err error) {
	switch err.(type) {
	case interface{ Error() string }:
	case myErr:
	case *myErr:
	}
}

func onAliasError(err E) {
	switch err.(type) {
	case error:
	case myErr:
	}
}

func onEmpty(x any) {
	switch x.(type) {
	case fmt.Stringer:
	case M:
	case T:
	}
}

func onEmptyEnforce(x any) {
	//exhaustive:enforce
	switch x.(type) {
	case M:
	case T:
	}
}

func ignored(x M) {
	//exhaustive:ignore
	switch x.(type) {
	case M:
	case T:
	}
}

func excluded(x Excluded) {
	switch x.(type) {
	case M:
	case T:
	}
}

func excludedEnforce(x Excluded) {
	//exhaustive:enforce
	switch x.(type) {
	case M:
	case T:
	}
}

func badDirective(x M) {
	//exhaustive:ignore extra
	switch x.(type) {
	case M:
	case T:
	}
}

func paren(x M) {
	switch x.(type) {
	case (M):
	case (*T), (T):
	case (*P):
	}
}

func qualified(x any) {
	switch x.(type) {
	case io.Reader:
	case io.ReadCloser:
	case *ReadOnly:
	case fmt.Stringer:
	}
}

type ReadOnly struct{}

func (*ReadOnly) Read([]byte) (int, error) { return 0, nil }

func aliases(x M) {
	switch x.(type) {
	case AliasM:
	case AliasT:
	case *AliasT:
	}
}

func generic(x M) {
	switch x.(type) {
	case M:
	case G[int]:
	case *G[string]:
	}
}

func chain(x any) {
	switch x.(type) {
	case M:
	case MN:
	case interface {
		M
		n()
		o()
	}:
	case T:
	}
}

func sameClause(x M) {
	switch x.(type) {
	case M, T:
	case N, *T:
	}
}

func later[Q M, R interface{ T }, S any](x M) {
	switch x.(type) {
	case M:
	case Q:
	case R:
	case S:
	}
}

func earlierIsInterfaceTypeParam[Q M](x M) {
	switch x.(type) {
	case Q:
	case T:
	case M:
	case *T:
	}
}

func withAssign(x M) {
	switch v := x.(type) {
	case M:
		_ = v
	case T:
		_ = v
	default:
		_ = v
	}
}

func nested(x M, y any) {
	switch x.(type) {
	case M:
		switch y.(type) {
		case any:
		case int:
		}
	case T:
	}
}

func dup(x any) {
	switch x.(type) {
	case M:
	case N:
	case T:
	case MN:
	}
}
