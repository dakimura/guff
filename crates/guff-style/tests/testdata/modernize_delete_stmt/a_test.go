package m

import (
	"context"
	"testing"
)

func TestA(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	use(ctx)
}

func TestB(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background()); defer cancel() // x
	use(ctx)
}

func TestC(t *testing.T) { ctx, cancel := context.WithCancel(context.Background())
	/* a */ defer cancel(); use(ctx)
}

func Test_foo(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	use(ctx)
}

func Test1(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	use(ctx)
}

func Testfoo(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	use(ctx)
}
