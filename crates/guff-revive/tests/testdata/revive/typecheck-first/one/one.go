// Package one imports a package of its own module, which revive's
// importer.Default() cannot resolve: TypeCheck errs, and time-equal — the only
// rule that calls it here — gives up.
package one

import (
	"time"

	"example.com/tc/sub"
)

// Same is silent upstream.
func Same(t1, t2 time.Time) bool {
	_ = sub.Now
	return t1 == t2
}
