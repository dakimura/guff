// Package foreignvalue has `$bound` and `$thunk` wrappers, but only of methods
// declared elsewhere: none of them can say anything about a function here.
package foreignvalue

import (
	"fmt"
	"sync"

	"example.com/dep"
)

type t struct{}

func (t) m(a int) int { return a * 2 }

func use() int { var d t; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

func done(wg *sync.WaitGroup) func() { return wg.Done }

func thunk() bool { return dep.Plain.Self != nil }

func box(p dep.Plain) string { return fmt.Sprint(p, &p, []dep.Plain{p}) }

func res(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func useRes() { _ = res(1); _ = res(2) }
