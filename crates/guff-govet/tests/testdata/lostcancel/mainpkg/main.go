// Package main: main.main is exempt from the path search, but a discarded
// cancel func is still reported there, and function literals inside it are
// searched as functions of their own.
package main

import "context"

var cond bool

func main() {
	ctx, _ := context.WithCancel(context.Background())
	_ = ctx
	ctx2, cancel := context.WithCancel(ctx)
	_ = ctx2
	if cond {
		cancel()
	}
	go func() {
		ctx3, cancel3 := context.WithCancel(ctx)
		_ = ctx3
		if cond {
			return
		}
		cancel3()
	}()
}

type T struct{}

// a main method is not exempt.
func (T) main() {
	_, cancel := context.WithCancel(context.Background())
	if cond {
		cancel()
	}
}
