package main

import (
	"os"
	"os/signal"
	"syscall"
)

// Every diagnostic here carries a single fix, so `--fix` applies them. A
// SIGKILL without SIGTERM in the call offers two fixes over the same call,
// which golangci counts as conflicting edits and skips the whole file for —
// those shapes live in bad.go.
func main() {
	c := make(chan os.Signal, 1)
	signal.Notify(c, os.Kill, syscall.SIGTERM)
	signal.Notify(c, syscall.SIGSTOP)
	signal.Notify(c,
		syscall.SIGTERM,
		os.Kill)
	signal.Reset(
		os.Interrupt,
		syscall.SIGSTOP, // stop
		syscall.SIGTERM,
	)
}
