// unexported-return returns before TypeCheck in a main package, so time-equal
// is still the only caller.
package main

import (
	"time"

	"example.com/tc/sub"
)

type hidden struct{}

// Exported returns an unexported type (not reported in package main).
func Exported() hidden { return hidden{} }

func main() {
	t := sub.Now()
	_ = t == time.Now()
}
