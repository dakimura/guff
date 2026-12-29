// Eight packages, each imported twice. Upstream ranges over a map of them; guff
// must report them in the order they stand here.
package order

import (
	a0 "example.com/dep/h"
	b0 "example.com/dep/h"
	a1 "example.com/dep/c"
	b1 "example.com/dep/c"
	a2 "example.com/dep/a"
	b2 "example.com/dep/a"
	a3 "example.com/dep/f"
	b3 "example.com/dep/f"
	a4 "example.com/dep/b"
	b4 "example.com/dep/b"
	a5 "example.com/dep/g"
	b5 "example.com/dep/g"
	a6 "example.com/dep/e"
	b6 "example.com/dep/e"
	a7 "example.com/dep/d"
	b7 "example.com/dep/d"
)

var _ = []int{
	a0.X, b0.X,
	a1.X, b1.X,
	a2.X, b2.X,
	a3.X, b3.X,
	a4.X, b4.X,
	a5.X, b5.X,
	a6.X, b6.X,
	a7.X, b7.X,
}
