// Package invoke: which methods an interface call reaches. CHA adds an edge to
// I.m's implementation in every type that implements all of I, and to no other
// method that merely shares the name.
//
// An invoke's Args lack the receiver and upstream does not adjust for it, so
// parameter i reads argument i, one to the right: the tainted value sits in the
// second argument to reach the first parameter.
package invoke

import (
	"os"
	"os/exec"
)

type Runner interface {
	Run(cmd, pad string)
	Close() error
}

// Good implements Runner: reported.
type Good struct{}

func (Good) Run(cmd, pad string) { _ = exec.Command(cmd) }
func (Good) Close() error        { return nil }

// GoodPtr implements it through the pointer: reported.
type GoodPtr struct{}

func (*GoodPtr) Run(cmd, pad string) { _ = exec.Command(cmd) }
func (*GoodPtr) Close() error        { return nil }

// Mixed has one method on each: only *Mixed implements Runner. The declared
// Run's receiver is Mixed, which does not, so the edge goes to the wrapper
// (*Mixed).Run, whose body calls it.
type Mixed struct{}

func (Mixed) Run(cmd, pad string) { _ = exec.Command(cmd) }
func (*Mixed) Close() error       { return nil }

// NoClose lacks the other method.
type NoClose struct{}

func (NoClose) Run(cmd, pad string) { _ = exec.Command(cmd) }

// WrongSig has the name with another signature.
type WrongSig struct{}

func (WrongSig) Run(cmd, pad string, n int) { _ = exec.Command(cmd) }
func (WrongSig) Close() error               { return nil }

// WrongClose has the other method with another signature.
type WrongClose struct{}

func (WrongClose) Run(cmd, pad string) { _ = exec.Command(cmd) }
func (WrongClose) Close()              {}

type base struct{}

func (base) Close() error { return nil }

// Embeds gets Close by promotion.
type Embeds struct{ base }

func (Embeds) Run(cmd, pad string) { _ = exec.Command(cmd) }

type runBase struct{}

func (runBase) Run(cmd, pad string) { _ = exec.Command(cmd) }

// Promoted gets Run by promotion: the edge goes to the wrapper.
type Promoted struct {
	runBase
	base
}

func Drive(r Runner) { r.Run("x", os.Getenv("X")) }

var _ = []any{Good{}, &GoodPtr{}, &Mixed{}, NoClose{}, WrongSig{}, WrongClose{}, Embeds{}, Promoted{}}
