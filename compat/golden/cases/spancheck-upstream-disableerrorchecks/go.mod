module github.com/jjti/go-spancheck/testdata/disableerrorchecks

go 1.20

require (
	go.opencensus.io v0.0.0
	go.opentelemetry.io/otel v0.0.0
)

replace go.opentelemetry.io/otel => ./stub/otel

replace go.opencensus.io => ./stub/opencensus
