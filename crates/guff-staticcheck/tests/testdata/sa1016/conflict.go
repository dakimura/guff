package main

import (
	"os"
	"os/signal"
	sc "syscall"
)

// Two single-fix diagnostics rewrite the same call, so their edits overlap.
func main() {
	c := make(chan os.Signal, 1)
	signal.Notify(c, sc.SIGSTOP, sc.SIGTERM, os.Kill)
	signal.Ignore(sc.SIGKILL)
}
