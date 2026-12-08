//go:build windows

package main

import (
	"errors"
	"os"
	"os/exec"
	"os/signal"
)

// execBinary runs the real guff as a child process (Windows has no
// execve), wiring the standard streams straight through and exiting with
// the child's code. Ctrl+C needs no forwarding: the console delivers it
// to the whole process group, child included — the wrapper only has to
// not die first, so it ignores the interrupt and lets the child's exit
// decide the result.
func execBinary(bin string, args []string) error {
	cmd := exec.Command(bin, args...)
	cmd.Stdin = os.Stdin
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr

	signal.Ignore(os.Interrupt)
	defer signal.Reset(os.Interrupt)

	if err := cmd.Run(); err != nil {
		var exitErr *exec.ExitError
		if errors.As(err, &exitErr) {
			os.Exit(exitErr.ExitCode())
		}
		return err
	}
	return nil
}
