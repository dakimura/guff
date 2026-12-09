// Package shapes measures lostcancel on control flow that a statement-tree
// walk gets wrong: goto, labeled break/continue, loops left by a conditional
// break, calls that never return, and definitions outside a plain statement
// list.
package shapes

import (
	"context"
	"log"
	"os"
	"time"

	"example.com/govetlostcancel/noret"
)

var cond bool

func use(context.Context) {}

// goto to a return: the return is reached without a use.
func gotoReturn() error {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		goto out
	}
	cancel()
	return nil
out:
	return nil
}

// goto backwards past a use.
func gotoBack() {
	ctx, cancel := context.WithCancel(context.Background())
again:
	use(ctx)
	if cond {
		cancel()
		return
	}
	goto again
}

// labeled break out of a nested loop, then return.
func labeledBreak() {
	ctx, cancel := context.WithCancel(context.Background())
outer:
	for {
		for i := 0; i < 3; i++ {
			if cond {
				break outer
			}
		}
		use(ctx)
		cancel()
		return
	}
	use(ctx)
}

// labeled continue that skips the use.
func labeledContinue(xs []int) {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
outer:
	for range xs {
		for range xs {
			if cond {
				continue outer
			}
			cancel()
		}
	}
}

// conditional break, then a use later in the loop body: the code after the
// loop is reached through the break without a use.
func breakThenUse() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	for {
		if cond {
			break
		}
		cancel()
		return
	}
}

// loop that is never left.
func neverLeft() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	_ = cancel
	for {
		ctx2, cancel2 := context.WithCancel(ctx)
		use(ctx2)
		if cond {
			continue
		}
		cancel2()
	}
}

// a local function that panics: same-package no-return fact.
func die() { panic("x") }

func localNoReturn() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		die()
	}
	cancel()
}

// another package's no-return function.
func otherPkgNoReturn() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		noret.Die()
	}
	if !cond {
		noret.Exit(1)
	}
	cancel()
}

// a function that may return.
func otherPkgMayReturn() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		noret.Maybe(cond)
		return
	}
	cancel()
}

// stdlib no-return calls.
func stdNoReturn() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		log.Fatal("x")
	}
	if !cond {
		os.Exit(2)
	}
	cancel()
}

type logger struct{}

func (logger) Fatal(...any) {}

// a local variable named log with a Fatal method that returns.
func localLogFatal() {
	log := logger{}
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		log.Fatal("x")
	}
	cancel()
}

// a no-return function value is not known not to return.
func funcValue(f func()) {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		f()
	}
	cancel()
}

// switch with fallthrough.
func switchFallthrough(n int) {
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	use(ctx)
	switch n {
	case 0:
		fallthrough
	case 1:
		cancel()
	case 2:
		return
	default:
		cancel()
	}
}

// select where every case uses it.
func selectAll(c chan int) {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	select {
	case <-c:
		cancel()
	case c <- 1:
		defer cancel()
	}
}

// select with a case that does not.
func selectSome(c chan int) {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	select {
	case <-c:
		cancel()
	case c <- 1:
	}
}

// definition in an if init.
func ifInit() {
	if ctx, cancel := context.WithCancel(context.Background()); cond {
		use(ctx)
		cancel()
	}
}

// definition in a switch init.
func switchInit(n int) {
	switch ctx, cancel := context.WithCancel(context.Background()); n {
	case 0:
		use(ctx)
		cancel()
	default:
		use(ctx)
	}
}

// definition in a for init.
func forInit() {
	for ctx, cancel := context.WithCancel(context.Background()); cond; {
		use(ctx)
		cancel()
	}
}

// a use in a defer within a function literal.
func funcLitUse() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	f := func() { cancel() }
	_ = f
}

// a definition inside a function literal.
func funcLitDef() {
	go func() {
		ctx, cancel := context.WithCancel(context.Background())
		use(ctx)
		if cond {
			return
		}
		cancel()
	}()
}

// var spec with a sibling that uses it.
func varSpecSibling() func() {
	var (
		ctx, cancel = context.WithCancel(context.Background())
		stop        = cancel
	)
	use(ctx)
	return stop
}

// var spec without one.
func varSpec() {
	var ctx, cancel = context.WithCancel(context.Background())
	use(ctx)
	if cond {
		return
	}
	cancel()
}

// a named result is used by a naked return, but not by one with results.
func namedResult() (cancel context.CancelFunc) {
	var ctx context.Context
	ctx, cancel = context.WithCancel(context.Background())
	use(ctx)
	if cond {
		return
	}
	return nil
}

// a named result of a function with no explicit return at the end.
func namedResultLoop() (cancel context.CancelFunc) {
	var ctx context.Context
	ctx, cancel = context.WithCancel(context.Background())
	use(ctx)
	for {
		if cond {
			return
		}
	}
}

// redefinition in a loop: the assignment itself is a use on the next pass.
func reassignInLoop(xs []int) {
	var cancel context.CancelFunc
	for range xs {
		var ctx context.Context
		ctx, cancel = context.WithCancel(context.Background())
		use(ctx)
	}
	cancel()
}

// the selector is an argument of the call, not its function.
func wrapped(f func(context.Context) (context.Context, context.CancelFunc)) (context.Context, context.CancelFunc) {
	return f(context.Background())
}

func selectorAsArg() {
	ctx, cancel := wrapped(context.WithCancel)
	use(ctx)
	if cond {
		return
	}
	cancel()
}

// cause variants.
func causeVariants() {
	ctx, cancel := context.WithCancelCause(context.Background())
	use(ctx)
	if cond {
		return
	}
	cancel(nil)
	ctx2, _ := context.WithDeadlineCause(ctx, time.Now(), nil)
	use(ctx2)
}

// unreachable code after a return.
func deadDef() {
	return
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	_ = cancel
}

// a range loop whose body uses it: the zero-iteration path does not.
func rangeUse(xs []int) {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	for range xs {
		cancel()
	}
}
