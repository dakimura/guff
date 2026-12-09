package shapes

import "context"

// ctrlflow builds cycleF first; building it builds cycleG while cycleF is in
// progress, so cycleG's CFG treats the call to cycleF as one that returns,
// although cycleF's final fact is no-return.
func cycleF() { cycleG(); for {} }

func cycleG() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		cycleF()
		return
	}
	cancel()
}

// the other order: cycleH is built first, with cycleI in progress only while
// cycleI's own body is built, so cycleH sees cycleI's final fact.
func cycleH() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		cycleI()
		return
	}
	cancel()
}

func cycleI() { cycleH(); for {} }

// a parameter named panic is not the builtin.
func shadowedPanic(panic func(string)) {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		panic("x")
		return
	}
	cancel()
}

// a parenthesized panic is not a bare identifier.
func parenPanic() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		(panic)("x")
		return
	}
	cancel()
}

// a function whose only abort is a parenthesized panic may return.
func dieParen() { (panic)("x") }

func parenPanicCallee() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		dieParen()
		return
	}
	cancel()
}

// the builtin panic does not return.
func bareP() {
	ctx, cancel := context.WithCancel(context.Background())
	use(ctx)
	if cond {
		panic("x")
	}
	cancel()
}
