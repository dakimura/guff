// Package body mentions C inside function bodies only.
package body

/*
static int twice(int n) { return 2 * n; }
*/
import "C"

import (
	"errors"
	"sync"
)

// Guard holds a lock.
type Guard struct {
	mu sync.Mutex
	N  int
}

// Hook is a function literal, whose body is one too.
var Hook = func(n int) error {
	if C.twice(C.int(n)) > 4 {
		return errors.New("big")
	}
	return nil
}

// Twice doubles n.
func Twice(n int) (int, error) {
	var r C.int = C.twice(C.int(n))
	return int(r), nil
}

// Close releases g.
func (g *Guard) Close() error {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.N = int(C.twice(1))
	return nil
}

// Old doubles n.
//
// Deprecated: use Twice.
func Old(n int) int { return int(C.twice(C.int(n))) }
