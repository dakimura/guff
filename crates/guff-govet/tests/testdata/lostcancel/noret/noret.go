// Package noret holds functions that never return, used from shapes through
// ctrlflow's cross-package no-return facts.
package noret

import "os"

// Die never returns.
func Die() { panic("die") }

// Exit never returns.
func Exit(code int) { os.Exit(code) }

// Maybe may return.
func Maybe(b bool) {
	if b {
		panic("maybe")
	}
}
