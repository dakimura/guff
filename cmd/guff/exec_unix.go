//go:build !windows

package main

import (
	"os"
	"syscall"
)

// execBinary replaces this process with the real guff via execve, so
// signals, the exit code, and process identity are guff's own — the
// wrapper leaves no parent process behind to distort any of them.
func execBinary(bin string, args []string) error {
	return syscall.Exec(bin, append([]string{bin}, args...), os.Environ())
}
