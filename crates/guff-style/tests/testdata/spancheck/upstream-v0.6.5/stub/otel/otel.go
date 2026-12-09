// Stub of go.opentelemetry.io/otel (v1.21.0, what spancheck v0.6.5's testdata
// requires), at the real import path: spancheck matches the rendered signature
// `(go.opentelemetry.io/otel/trace.Tracer).Start`, so only the paths and the
// names the testdata calls have to be real.
package otel

import "go.opentelemetry.io/otel/trace"

func Tracer(name string, opts ...trace.TracerOption) trace.Tracer { return nil }
