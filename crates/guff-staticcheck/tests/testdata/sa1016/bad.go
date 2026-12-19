package main

import (
	"os"
	"os/signal"
	"syscall"
)

func main() {
	c := make(chan os.Signal, 1)
	signal.Notify(c, os.Kill)
	signal.Ignore(syscall.SIGKILL)
	signal.Ignore(os.Signal(syscall.SIGKILL))
	signal.Notify(c, os.Interrupt, syscall.SIGKILL, os.Interrupt)
}
