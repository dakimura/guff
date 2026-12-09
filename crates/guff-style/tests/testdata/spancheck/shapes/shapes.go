// Control-flow shapes the upstream testdata does not reach: each one sends
// upstream's CFG search through a different go/cfg block kind.
package shapes

import (
	"context"
	"errors"
	"os"

	"go.opentelemetry.io/otel"
	"go.opentelemetry.io/otel/codes"
	"go.opentelemetry.io/otel/trace"
)

var errX = errors.New("x")

func switchErr(n int) error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	switch n {
	case 1:
		return errX
	case 2, 3:
		span.SetStatus(codes.Error, "x")
		return errX
	default:
		fallthrough
	case 4:
		return nil
	}
}

func typeSwitchErr(v any) error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	switch v.(type) {
	case int:
		return errX
	}
	return nil
}

func selectErr(ch chan int) error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	select {
	case <-ch:
		return errX
	case x := <-ch:
		_ = x
	default:
	}
	return nil
}

func forPostErr() error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	for i := 0; i < 3; i++ {
		if i == 2 {
			return errX
		}
	}
	return nil
}

func rangeErr(xs []int) error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	for range xs {
		return errX
	}
	return nil
}

func labelGoto() error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	goto out
out:
	return errX
}

func labeledBreak(xs []int) error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
outer:
	for range xs {
		for range xs {
			break outer
		}
		return errX
	}
	return nil
}

func panics() {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	if true {
		panic("x")
	}
	span.End()
}

func exits() {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	os.Exit(1)
	span.End()
}

func endInBranch(b bool) {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	if b {
		span.End()
		return
	}
}

func endInClosure() {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	f := func() { span.End() }
	f()
}

func endInNestedClosure() {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	f := func() {
		g := func() { span.End() }
		g()
	}
	f()
}

func namedResult() (err error) {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	if err != nil {
		return
	}
	return err
}

func wrappedReturn() (int, error) {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	return pair()
}

func pair() (int, error) { return 0, errX }

func ptrErr() *myErr {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	return &myErr{}
}

type myErr struct{}

func (*myErr) Error() string { return "" }

func otherVarEnd() {
	ctx, span := otel.Tracer("t").Start(context.Background(), "s")
	_ = ctx
	other := span
	other.End()
}

func paramSpan(span trace.Span) {
	_, span = otel.Tracer("t").Start(context.Background(), "s")
}

func fieldAssign(s *holder) {
	_, s.span = otel.Tracer("t").Start(context.Background(), "s")
}

type holder struct{ span trace.Span }

func passedAlong() {
	consume(otel.Tracer("t").Start(context.Background(), "s"))
}

func consume(context.Context, trace.Span) {}

func varBlock() error {
	var (
		ctx, span = otel.Tracer("t").Start(context.Background(), "s")
	)
	_ = ctx
	if span.IsRecording() {
		return errX
	}
	span.End()
	return nil
}

func deferNonLit() error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer cleanup(span)
	return errX
}

func cleanup(trace.Span) {}

func loopShadow(xs []int) {
	for range xs {
		_, span := otel.Tracer("t").Start(context.Background(), "s")
		if len(xs) > 1 {
			continue
		}
		span.End()
	}
}

// An ignore signature naming a package-level function variable: upstream
// matches `types.ObjectString`, which package-qualifies it
// (`var example.com/spancheckshapes.recordVar func(...)`).
var recordVar = func(span trace.Span, err error) {}

func ignoredByVar() error {
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	recordVar(span, errX)
	return errX
}

// The same with a local function variable: not package-level, so its string
// has no qualifier and the pattern does not match.
func notIgnoredByLocalVar() error {
	recordVar := func(span trace.Span, err error) {}
	_, span := otel.Tracer("t").Start(context.Background(), "s")
	defer span.End()
	recordVar(span, errX)
	return errX
}
