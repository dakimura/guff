// Stub of go.opencensus.io/trace (v0.24.0): the package-level start functions
// spancheck's default signatures name, and the *Span methods the testdata calls.
package trace

import "context"

type SpanContext struct{}

type Status struct {
	Code    int32
	Message string
}

type StartOption func(*StartOptions)
type StartOptions struct{}

type Span struct{}

func (s *Span) End()                     {}
func (s *Span) IsRecordingEvents() bool  { return false }
func (s *Span) SetStatus(status Status)  {}
func (s *Span) SpanContext() SpanContext { return SpanContext{} }

func StartSpan(ctx context.Context, name string, o ...StartOption) (context.Context, *Span) {
	return ctx, nil
}

func StartSpanWithRemoteParent(ctx context.Context, name string, parent SpanContext, o ...StartOption) (context.Context, *Span) {
	return ctx, nil
}
