package shapes

import (
	cx "context"
)

// an aliased import is matched by the package path.
func aliasedImport() {
	ctx, cancel := cx.WithCancel(cx.Background())
	use(ctx)
	if cond {
		return
	}
	cancel()
	_, _ = cx.WithTimeout(ctx, 0)
}

type fakeContext struct{}

func (fakeContext) WithCancel(cx.Context) (cx.Context, func()) { return nil, nil }

// a local variable named context is matched by its name.
func localNamedContext() {
	context := fakeContext{}
	ctx, cancel := context.WithCancel(cx.Background())
	use(ctx)
	if cond {
		return
	}
	cancel()
}

// a main function outside package main is not exempt.
func main() {
	ctx, cancel := cx.WithCancel(cx.Background())
	use(ctx)
	if cond {
		return
	}
	cancel()
}
