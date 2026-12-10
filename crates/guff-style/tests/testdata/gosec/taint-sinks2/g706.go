package p

import (
	"context"
	"log/slog"
	"net/http"
	"os"
)

// Package-level slog functions: the message argument is checked, the
// attribute pairs are not.
func PkgFuncs(ctx context.Context, r *http.Request) {
	v := r.FormValue("v")
	slog.Info(v)
	slog.Info("m", "k", v)
	slog.InfoContext(ctx, v)
	slog.WarnContext(ctx, v)
	slog.ErrorContext(ctx, v)
	slog.DebugContext(ctx, v)
	slog.InfoContext(ctx, "m", "k", v)
	slog.Log(ctx, slog.LevelInfo, v)
	slog.Log(ctx, slog.LevelInfo, "m", "k", v)
	slog.LogAttrs(ctx, slog.LevelInfo, v)
	slog.LogAttrs(ctx, slog.LevelInfo, "m", slog.String("k", v))
}

type ctxKey struct{}

// A tainted context is not the message.
func TaintedCtx(r *http.Request) {
	ctx := context.WithValue(r.Context(), ctxKey{}, r.FormValue("v"))
	slog.InfoContext(ctx, "m")
	slog.Log(ctx, slog.LevelWarn, "m")
}

// A tainted level is not the message either.
func TaintedLevel(ctx context.Context) {
	var lvl slog.Level
	_ = lvl.UnmarshalText([]byte(os.Getenv("LVL")))
	slog.Log(ctx, lvl, "m")
}

// (*slog.Logger) methods: the receiver is args[0] of the static call.
func PtrLogger(ctx context.Context, r *http.Request, l *slog.Logger) {
	v := r.URL.Query().Get("v")
	l.Info(v)
	l.Warn(v)
	l.Error(v)
	l.Debug(v)
	l.Info("m", "k", v)
	l.InfoContext(ctx, v)
	l.WarnContext(ctx, v)
	l.ErrorContext(ctx, v)
	l.DebugContext(ctx, v)
	l.DebugContext(ctx, "m", "k", v)
	l.Log(ctx, slog.LevelInfo, v)
	l.Log(ctx, slog.LevelInfo, "m", v)
	l.LogAttrs(ctx, slog.LevelInfo, v)
	l.LogAttrs(ctx, slog.LevelInfo, "m", slog.String("k", v))
}

// A slog.Logger value: the call still goes to the pointer method.
func ValueLogger(r *http.Request) {
	var l slog.Logger
	l.Info(r.FormValue("v"))
}

// slog.Default() and With() results.
func DefaultLogger(r *http.Request) {
	slog.Default().Warn(r.FormValue("v"))
	slog.Default().With("k", "v").Error(r.FormValue("v"))
	slog.New(slog.NewTextHandler(os.Stderr, nil)).Info(os.Getenv("X"))
}

type svc struct {
	log *slog.Logger
}

// A logger held in a field.
func (s *svc) Handle(w http.ResponseWriter, r *http.Request) {
	s.log.Info(r.FormValue("v"))
	s.log.InfoContext(r.Context(), "ok", "k", r.FormValue("v"))
}

type embeds struct {
	*slog.Logger
}

// A promoted method through an embedded *slog.Logger.
func (e embeds) Handle(r *http.Request) {
	e.Info(r.FormValue("v"))
	e.LogAttrs(r.Context(), slog.LevelInfo, r.FormValue("v"))
}

// Method value and method expression.
func MethodValue(r *http.Request, l *slog.Logger) {
	f := l.Info
	f(r.FormValue("v"))
	g := (*slog.Logger).Warn
	g(l, r.FormValue("v"))
}

// Interface holding a logger: an invoke on a non-slog interface.
type infoer interface {
	Info(msg string, args ...any)
}

func ViaInterface(r *http.Request, l infoer) {
	l.Info(r.FormValue("v"))
}

// Untainted messages are silent everywhere.
func Clean(ctx context.Context, l *slog.Logger) {
	slog.InfoContext(ctx, "static")
	l.Info("static")
	l.Log(ctx, slog.LevelInfo, "static")
}

// Sanitized messages.
func Sanitized(r *http.Request, l *slog.Logger) {
	l.Info(strconvQuote(r.FormValue("v")))
}

// Method expressions called directly: the thunk has no package upstream, so
// it is no sink — not even the package function of the same name.
func Thunks(r *http.Request, l *slog.Logger) {
	(*slog.Logger).InfoContext(l, r.Context(), "static")
	(*slog.Logger).Info(l, r.FormValue("v"))
	(*slog.Logger).Log(l, r.Context(), slog.LevelInfo, r.FormValue("v"))
}
