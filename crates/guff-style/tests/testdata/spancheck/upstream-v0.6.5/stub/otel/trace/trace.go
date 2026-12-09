// Stub of go.opentelemetry.io/otel/trace: the method set spancheck v0.6.5's
// testdata calls, with the real signatures.
package trace

import (
	"context"

	"go.opentelemetry.io/otel/codes"
)

type SpanContext struct{}

type SpanEndOption interface{ applySpanEnd() }
type EventOption interface{ applyEvent() }
type SpanStartOption interface{ applySpanStart() }
type TracerOption interface{ apply() }

type Span interface {
	End(options ...SpanEndOption)
	IsRecording() bool
	RecordError(err error, options ...EventOption)
	SpanContext() SpanContext
	SetStatus(code codes.Code, description string)
	SetName(name string)
}

type Tracer interface {
	Start(ctx context.Context, spanName string, opts ...SpanStartOption) (context.Context, Span)
}
