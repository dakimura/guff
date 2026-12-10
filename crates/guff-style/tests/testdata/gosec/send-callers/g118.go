// G118 (gosec v2.30.0, PHASE10-LEDGER linters-b gosec #7): a cancel sent on a
// channel (`*ssa.Send` with X == cancel) has been handed to the receiver.
// Only the sent value counts, and only a plain send statement: a send case of
// a `select` is an `*ssa.Select`, not an `*ssa.Send`.
package g118

import (
	"context"
	"time"
)

// Sent on a send-only channel parameter: not reported (upstream sample).
func handOff(ctx context.Context, cancels chan<- context.CancelFunc) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	cancels <- cancel
	return ctx
}

// Only the context is sent, the cancel is dropped: reported (upstream sample).
func handOffCtx(ctx context.Context, ctxs chan<- context.Context) {
	ctx, cancel := context.WithCancel(ctx)
	_ = cancel
	ctxs <- ctx
}

// A local buffered channel.
func localChan(ctx context.Context) (context.Context, chan context.CancelFunc) {
	ch := make(chan context.CancelFunc, 1)
	ctx, cancel := context.WithTimeout(ctx, 0)
	ch <- cancel
	return ctx, ch
}

// Another func value is sent; the cancel itself is dropped: reported.
func sendOther(ctx context.Context, ch chan<- context.CancelFunc) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	_ = cancel
	ch <- func() {}
	return ctx
}

// Sent as a plain func(): the ChangeType is followed to the Send.
func sendAsFunc(ctx context.Context, ch chan<- func()) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	ch <- cancel
	return ctx
}

// Sent boxed in an interface: the MakeInterface is followed to the Send.
func sendAsAny(ctx context.Context, ch chan<- any) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	ch <- cancel
	return ctx
}

// Sent from a goroutine closure that captured it.
func sendInClosure(ctx context.Context, ch chan<- context.CancelFunc) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	go func() {
		ch <- cancel
	}()
	return ctx
}

// A send case of a select is not an *ssa.Send.
func sendInSelect(ctx context.Context, ch chan<- context.CancelFunc) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	select {
	case ch <- cancel:
	default:
	}
	return ctx
}

// Sent through a local variable copy.
func sendCopy(ctx context.Context, ch chan<- context.CancelFunc) context.Context {
	ctx, cancel := context.WithDeadline(ctx, time.Now())
	c := cancel
	ch <- c
	return ctx
}

// The cancel's channel element is a struct holding it: a Store into a field,
// not a Send of the cancel.
type holder struct{ stop context.CancelFunc }

func sendStruct(ctx context.Context, ch chan<- holder) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	ch <- holder{stop: cancel}
	return ctx
}
