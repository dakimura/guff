// Package assign is what `config.global.audit` adds: blank-assigned errors.
package assign

import (
	"bytes"
	"errors"
	"os"
)

type E = error

func one() error              { return nil }
func aliased() E              { return nil }
func aliasedTwo() (int, E)    { return 0, nil }
func two() (int, error)       { return 0, nil }
func errFirst() (error, int)  { return nil, 0 }
func twoErrs() (error, error) { return nil, nil }
func none() int               { return 0 }
func own() *os.PathError      { return nil }

// allowed is on the configured list, under the package's own name.
func allowed() error { return nil }

type lower struct{}

func (lower) Do() error { return nil }

type Upper struct{}

func (Upper) Do() error { return nil }

var _ = one()

var _, _ = two()

func use(b *bytes.Buffer, m map[string]error, s struct{ e error }) {
	_ = one()
	_ = aliased()
	_, _ = aliasedTwo()
	n, _ := two()
	_, err := two()
	_, _ = two()
	_, _ = errFirst()
	_, _ = twoErrs()
	err, _ = twoErrs()
	_, err = twoErrs()
	_ = none()
	_ = own()
	_, _ = one(), one()
	err, _ = one(), one()
	_, err = none(), one()
	_, _ = none(), one()
	_, _ = b.Write(nil)
	_ = os.Unsetenv("")
	_ = (one())
	_ = errors.New("x")
	m["a"], _ = one(), one()
	s.e = one()

	var _ = one()
	if _ = one(); n > 0 {
	}
	for _, _ = two(); n > 0; _ = one() {
	}
	one()
	aliased()
	aliasedTwo()
	own()
	twoErrs()
	_ = allowed()
	_, _ = allowed(), one()
	allowed()
	var l lower
	l.Do()
	_ = l.Do()
	var u Upper
	u.Do()
	_ = u.Do()
	_ = err
	func() {
		_ = one()
	}()
}
