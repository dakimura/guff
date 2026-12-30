package a

import (
	"context"

	"example.com/dep"
)

type box[T any] struct{ v T }

func (b box[T]) die()     { panic(b.v) }
func (b *box[T]) diePtr() { b.die() }

type plain struct{}

func (plain) die() { panic(1) }

func dieT[T any](v T) { panic(v) }

func wrapBox() { box[int]{}.die() }

func NilBox(p *int) int {
	if p != nil {
		box[int]{}.die()
	}
	return *p
}

func SABox(p *int) int {
	if p == nil {
		box[int]{}.die()
	}
	return *p
}

func useBox(x int, unusedParam int) int {
	box[int]{}.die()
	return unusedParam
}

func wasteBox() int {
	x := 1
	box[int]{}.die()
	x = 2
	return x
}

func CancelBox(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		box[int]{}.die()
		return ctx
	}
	cancel()
	return ctx
}

var _ = useBox(1, 2)

func NilBoxPtr(p *int) int {
	if p != nil {
		(&box[int]{}).diePtr()
	}
	return *p
}

func SABoxPtr(p *int) int {
	if p == nil {
		(&box[int]{}).diePtr()
	}
	return *p
}

func useBoxPtr(x int, unusedParam int) int {
	(&box[int]{}).diePtr()
	return unusedParam
}

func wasteBoxPtr() int {
	x := 1
	(&box[int]{}).diePtr()
	x = 2
	return x
}

func CancelBoxPtr(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		(&box[int]{}).diePtr()
		return ctx
	}
	cancel()
	return ctx
}

var _ = useBoxPtr(1, 2)

func NilPlain(p *int) int {
	if p != nil {
		plain{}.die()
	}
	return *p
}

func SAPlain(p *int) int {
	if p == nil {
		plain{}.die()
	}
	return *p
}

func usePlain(x int, unusedParam int) int {
	plain{}.die()
	return unusedParam
}

func wastePlain() int {
	x := 1
	plain{}.die()
	x = 2
	return x
}

func CancelPlain(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		plain{}.die()
		return ctx
	}
	cancel()
	return ctx
}

var _ = usePlain(1, 2)

func NilGen(p *int) int {
	if p != nil {
		dieT(1)
	}
	return *p
}

func SAGen(p *int) int {
	if p == nil {
		dieT(1)
	}
	return *p
}

func useGen(x int, unusedParam int) int {
	dieT(1)
	return unusedParam
}

func wasteGen() int {
	x := 1
	dieT(1)
	x = 2
	return x
}

func CancelGen(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		dieT(1)
		return ctx
	}
	cancel()
	return ctx
}

var _ = useGen(1, 2)

func NilWrap(p *int) int {
	if p != nil {
		wrapBox()
	}
	return *p
}

func SAWrap(p *int) int {
	if p == nil {
		wrapBox()
	}
	return *p
}

func useWrap(x int, unusedParam int) int {
	wrapBox()
	return unusedParam
}

func wasteWrap() int {
	x := 1
	wrapBox()
	x = 2
	return x
}

func CancelWrap(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		wrapBox()
		return ctx
	}
	cancel()
	return ctx
}

var _ = useWrap(1, 2)

func NilExpr(p *int) int {
	if p != nil {
		box[int].die(box[int]{})
	}
	return *p
}

func SAExpr(p *int) int {
	if p == nil {
		box[int].die(box[int]{})
	}
	return *p
}

func useExpr(x int, unusedParam int) int {
	box[int].die(box[int]{})
	return unusedParam
}

func wasteExpr() int {
	x := 1
	box[int].die(box[int]{})
	x = 2
	return x
}

func CancelExpr(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		box[int].die(box[int]{})
		return ctx
	}
	cancel()
	return ctx
}

var _ = useExpr(1, 2)

// Methods of a generic type that call each other: the body built while the
// other is in progress sees it as one that may return.

func (b box[T]) ping(ctx context.Context, n int) {
	ctx, cancel := context.WithCancel(ctx)
	if n > 0 {
		b.pong(ctx, n-1)
		return
	}
	cancel()
	panic(n)
}

func (b box[T]) pong(ctx context.Context, n int) {
	ctx, cancel := context.WithCancel(ctx)
	if n > 0 {
		b.ping(ctx, n-1)
		return
	}
	cancel()
	panic(n)
}

var _, _ = box[int].ping, box[int].pong

func NilDepDie(p *int) int {
	if p != nil {
		dep.Box[int]{}.Die()
	}
	return *p
}

func useDepDie(x int, unusedParam int) int {
	dep.Box[int]{}.Die()
	return unusedParam
}

func CancelDepDie(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		dep.Box[int]{}.Die()
		return ctx
	}
	cancel()
	return ctx
}

var _ = useDepDie(1, 2)

func NilDepLoop(p *int) int {
	if p != nil {
		(&dep.Box[int]{}).Loop()
	}
	return *p
}

func useDepLoop(x int, unusedParam int) int {
	(&dep.Box[int]{}).Loop()
	return unusedParam
}

func CancelDepLoop(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		(&dep.Box[int]{}).Loop()
		return ctx
	}
	cancel()
	return ctx
}

var _ = useDepLoop(1, 2)

func NilDepWrap(p *int) int {
	if p != nil {
		dep.Wrap()
	}
	return *p
}

func useDepWrap(x int, unusedParam int) int {
	dep.Wrap()
	return unusedParam
}

func CancelDepWrap(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		dep.Wrap()
		return ctx
	}
	cancel()
	return ctx
}

var _ = useDepWrap(1, 2)

// What go/cfg asks about, and in which order: a call in dead code too (so dc2
// is built while dc1 is in progress), a parenthesized call never, a dead break
// not at all, and a goto is followed.

func (b box[T]) dc1(n int) { panic(n); b.dc2(n) }
func (b box[T]) dc2(n int) { b.dc1(n) }

func dc1(n int) { panic(n); dc2(n) }
func dc2(n int) { dc1(n) }

func (b box[T]) paren(n int) { (b.dc1(n)) }
func paren(n int)            { (dieT(n)) }

func deadBreak(n int) {
	for {
		panic(n)
		break
	}
}

func jumps(n int) {
	goto L
L:
	panic(n)
}

func jumpsBack(n int) {
	if n > 0 {
		goto end
	}
	panic(n)
end:
}

func NilDC1(p *int) int {
	if p != nil {
		dc1(1)
	}
	return *p
}

func CancelDC1(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		dc1(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilDC2(p *int) int {
	if p != nil {
		dc2(1)
	}
	return *p
}

func CancelDC2(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		dc2(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilBoxDC1(p *int) int {
	if p != nil {
		box[int]{}.dc1(1)
	}
	return *p
}

func CancelBoxDC1(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		box[int]{}.dc1(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilBoxDC2(p *int) int {
	if p != nil {
		box[int]{}.dc2(1)
	}
	return *p
}

func CancelBoxDC2(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		box[int]{}.dc2(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilParen(p *int) int {
	if p != nil {
		paren(1)
	}
	return *p
}

func CancelParen(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		paren(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilBoxParen(p *int) int {
	if p != nil {
		box[int]{}.paren(1)
	}
	return *p
}

func CancelBoxParen(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		box[int]{}.paren(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilDeadBreak(p *int) int {
	if p != nil {
		deadBreak(1)
	}
	return *p
}

func CancelDeadBreak(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		deadBreak(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilJumps(p *int) int {
	if p != nil {
		jumps(1)
	}
	return *p
}

func CancelJumps(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		jumps(1)
		return ctx
	}
	cancel()
	return ctx
}

func NilJumpsBack(p *int) int {
	if p != nil {
		jumpsBack(1)
	}
	return *p
}

func CancelJumpsBack(ctx context.Context, b bool) context.Context {
	ctx, cancel := context.WithCancel(ctx)
	if b {
		jumpsBack(1)
		return ctx
	}
	cancel()
	return ctx
}
