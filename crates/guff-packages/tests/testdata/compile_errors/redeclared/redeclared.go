// Package redeclared declares a name twice in one scope: the error says where
// the other declaration is.
package redeclared

import (
	"fmt"
	str "strings"
)

var str = fmt.Sprint()

type thing struct {
	a int
	a string
}

func (thing) m() {}

func (*thing) m() {}

const thing = 1

func local(p int) {
	var p string
	type l int
	const l = 1
}

func tparam[P, P any]() {}
