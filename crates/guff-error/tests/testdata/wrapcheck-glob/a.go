// Package a returns an unwrapped error from each package under ext/, cls/,
// q/ and neg/. The config's ignore-package-globs (gobwas/glob v1.0.0, no
// separator) skips one package of each pair: an alternation, a character
// class, `?`, and a negated class.
package a

import (
	"example.com/wrapcheckglob/cls/a"
	"example.com/wrapcheckglob/cls/c"
	"example.com/wrapcheckglob/ext/su"
	"example.com/wrapcheckglob/ext/sub"
	nega "example.com/wrapcheckglob/neg/a"
	negb "example.com/wrapcheckglob/neg/b"
	"example.com/wrapcheckglob/q/x"
	"example.com/wrapcheckglob/q/xy"
)

func Sub() error  { return sub.F() }
func Su() error   { return su.F() }
func ClsA() error { return a.F() }
func ClsC() error { return c.F() }
func QX() error   { return x.F() }
func QXY() error  { return xy.F() }
func NegA() error { return nega.F() }
func NegB() error { return negb.F() }
