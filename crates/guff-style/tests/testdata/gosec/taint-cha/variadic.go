// Package variadic: go/ssa passes a variadic tail as one slice operand, so an
// argument's index is the parameter's, and a walk that cannot look through the
// slice stops there.
package variadic

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

type job struct{ path, dir, name string }

// Constructors: isCalleValueTainted loses taint inside a packed tail.
func newJoined(dir string) *job {
	j := &job{}
	j.path = filepath.Join(dir, "x")
	return j
}

func newTrimmed(dir string) *job {
	j := &job{}
	j.path = strings.TrimSpace(dir)
	return j
}

func newSprintf(format, dir string) *job {
	j := &job{}
	j.path = fmt.Sprintf(format, dir)
	return j
}

func newSpread(parts ...string) *job {
	j := &job{}
	j.path = filepath.Join(parts...)
	return j
}

func newLast(name string, parts ...string) *job {
	j := &job{}
	j.name = name
	j.path = strings.Join(parts, "/")
	return j
}

func Constructors() {
	_ = exec.Command(newJoined(os.Getenv("A")).path)
	_ = exec.Command(newTrimmed(os.Getenv("A")).path)
	_ = exec.Command(newSprintf("%s", os.Getenv("A")).path)
	_ = exec.Command(newSprintf(os.Getenv("A"), "x").path)
	_ = exec.Command(newSpread(os.Getenv("A")).path)
	_ = exec.Command(newSpread("x", os.Getenv("A")).path)
	_ = exec.Command(newLast("n", "x", os.Getenv("A")).path)
	_ = exec.Command(newLast(os.Getenv("A"), "x").path)
	_ = exec.Command(newLast("n").path)
}

// doTaintedArgsFlowToReturn: any tail argument taints the variadic parameter.
func pick(first string, rest ...string) string { return rest[0] }

func pickFirst(first string, rest ...string) string { return first }

func Returns(xs []string) {
	_ = exec.Command(pick("a", os.Getenv("A")))
	_ = exec.Command(pick("a", "b", os.Getenv("A")))
	_ = exec.Command(pick("a", "b", "c", os.Getenv("A")))
	_ = exec.Command(pick(os.Getenv("A"), "b", "c"))
	_ = exec.Command(pickFirst("a", "b", os.Getenv("A")))
	_ = exec.Command(pickFirst(os.Getenv("A"), "b"))
	_ = exec.Command(pick("a", append(xs, os.Getenv("A"))...))
}

// isParameterTainted: every tail argument reaches the variadic parameter.
func second(parts ...string) { _ = exec.Command(parts[0]) }

func none(parts ...string) { _ = exec.Command(parts[0]) }

func empty(parts ...string) { _ = exec.Command("ls", parts...) }

type multi interface {
	Multi(name string, parts ...string)
}

type M struct{}

func (M) Multi(name string, parts ...string) { _ = exec.Command(name) }

type M2 struct{}

func (M2) Multi2(name, mid string, parts ...string) { _ = exec.Command(parts[0]) }

type multi2 interface {
	Multi2(name, mid string, parts ...string)
}

func Callers(m multi, m2 multi2) {
	second("a", os.Getenv("A"))
	none("a", "b")
	empty()
	// An invoke's Args lack the receiver, and upstream does not adjust for it:
	// parameter i reads argument i, one to the right.
	m.Multi("a", "b", os.Getenv("A"))
	m2.Multi2("a", "b", "c", os.Getenv("A"))
}

// A make'd buffer filled by a call.
func fill(dst []byte, src ...string) { copy(dst, src[0]) }

func gather(name string, bufs ...[]byte) {}

func Buffers() {
	a := make([]byte, 8)
	fill(a, "x", os.Getenv("A"))
	_ = exec.Command(string(a))

	b := make([]byte, 8)
	gather(os.Getenv("A"), b)
	_ = exec.Command(string(b))

	c := make([]byte, 8)
	gather("n", c, []byte(os.Getenv("A")))
	_ = exec.Command(string(c))
}

var _ = []any{M{}, M2{}}
