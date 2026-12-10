package p

import (
	"context"
	"net/http"
	"os"
	"os/exec"
	"strconv"
)

func strconvQuote(s string) string { return strconv.Quote(s) }

// The context argument is not a command.
func CtxOnly(r *http.Request) {
	_ = exec.CommandContext(r.Context(), "ls")
	ctx := context.WithValue(r.Context(), ctxKey{}, r.FormValue("x"))
	_ = exec.CommandContext(ctx, "ls", "-l")
}

// The name (arg 1).
func Name(ctx context.Context, r *http.Request) {
	_ = exec.CommandContext(ctx, r.FormValue("cmd"))
	_ = exec.CommandContext(ctx, os.Getenv("SHELL"), "-c", "true")
}

// The argv slice (arg 2).
func Argv(ctx context.Context, r *http.Request) {
	_ = exec.CommandContext(ctx, "ls", r.FormValue("dir"))
	_ = exec.CommandContext(ctx, "ls", "-l", os.Getenv("HOME"))
	args := []string{"-l", r.FormValue("dir")}
	_ = exec.CommandContext(ctx, "ls", args...)
}

// exec.Command still checks everything.
func Command(r *http.Request) {
	_ = exec.Command(r.FormValue("cmd"))
	_ = exec.Command("ls", r.FormValue("dir"))
}

// Both ctx and name tainted: one finding.
func Both(r *http.Request) {
	_ = exec.CommandContext(r.Context(), r.FormValue("cmd"))
}

// Clean.
func Clean2(ctx context.Context) {
	_ = exec.CommandContext(ctx, "ls", "-l")
}

// The tainted element is not the first of the packed argv.
func ArgvTail(ctx context.Context) {
	_ = exec.CommandContext(ctx, "ls", "-l", "-a", os.Getenv("HOME"))
	_ = exec.CommandContext(ctx, "ls", os.Getenv("HOME"), "-l")
	_ = exec.CommandContext(ctx, "ls", []string{"-l", os.Getenv("HOME")}...)
}

type runner struct{}

func (runner) CommandContext(ctx context.Context, name string) {}

// A method value of an exec function is not a method; the thunk of a local
// method named like the sink is not one either.
func NotExec(ctx context.Context, r *http.Request) {
	f := exec.CommandContext
	_ = f(ctx, r.FormValue("cmd"))
	runner.CommandContext(runner{}, ctx, r.FormValue("cmd"))
}
