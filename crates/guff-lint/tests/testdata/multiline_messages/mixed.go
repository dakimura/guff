// Package mixed holds expressions broken over lines, and expressions with a
// comment inside, where the other linters quote them.
package mixed

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"strings"
	"testing"
	"time"
)

type deep struct{ in struct{ ctx context.Context } }

func durations(d time.Duration, f func(int, int) time.Duration) {
	_ = d *
		time.Second
	_ = f(1,
		2) * time.Second
	_ = (d + /* c */ d) * time.Second
	_ = f(0xFF, 1) * time.Second
}

func errs(err error, w struct{ e error }) error {
	if err ==
		w.
			e {
		return nil
	}
	if err != w. // c
			e {
		return nil
	}
	return errors.New("a" +
		"b\u00e9\x01")
}

func nested(a, b bool) {
	if a &&
		b {
		if b {
			if a {
				if b {
					println()
				}
			}
		}
	}
}

func prints(s struct{ sb *strings.Builder }, t *testing.T) {
	fmt.Println(fmt.Sprintf("%d",
		1))
	fmt.
		Println(fmt.Sprintf("%d", 1))
	s.
		sb.WriteString(fmt.Sprintf("%d", 1))
	s.sb.WriteString(fmt.Sprintf("%d %d", 1,
		2))
	t.
		Error(fmt.Sprintf("%d", 1))
	(t).Error(fmt.Sprintf("%d", 2))
	_ = errors.New(fmt.Sprintf("%d",
		1))
	_ = errors.
		New(fmt.Sprintf("%d", 1))
}

func counts(a []int, i int) {
	a[i] += 1
	a[i+
		1] += 1
	a[i] -=
		1
	a[f(i,
		2)] -= 1
}

func f(int, int) int { return 0 }

var aSecs,
	bSecs time.Duration = 1, 2

func results() (int, struct {
	a int
}, struct {
	a int
}, error) {
	return 0, struct{ a int }{}, struct{ a int }{}, nil
}

func contexts(d deep, ctx context.Context) {
	for range 3 {
		d.in.
			ctx = context.Background()
		d.in.ctx = context.WithValue(d.in.ctx, d, 1)
	}
	for range 3 {
		d.in.
			ctx = context.Background()
		d.in.
			ctx = context.WithValue(d.in.ctx, d, 1)
	}
	for range 3 {
		(ctx) = context.Background()
		ctx = context.WithValue(ctx, d, 1)
	}
}

func configs(b bool) {
	_ = tls.Config{InsecureSkipVerify: !!b}
	_ = tls.Config{CipherSuites: []uint16{tls.
		TLS_RSA_WITH_RC4_128_SHA}}
}

func ifReturn(f func() error) error {
	if err := f(); err != nil {
		return err
	}
	return nil
}
