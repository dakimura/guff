// Package shadow holds names that are import names too.
package shadow

import (
	"bytes"
	"fmt"
	"go/ast"
	"math/rand/v2"
	"os"
	str "strings"
)

type conf struct{ os int }

func (conf) fmt() {}

func names(i any, bytes int) {
	fmt := 1
	_ = fmt
	fmt = 2
	switch os := i.(type) {
	case int:
		_ = os
	}
	for ast := range 3 {
		_ = ast
	}
	{
		fmt := 3
		_ = fmt
	}
	var str = 1
	_ = str + bytes
os:
	for {
		break os
	}
	_ = func(rand int) (v2 int) { return rand }
	_ = conf{os: 1}
	_ = [1]int{}[fmt]
}

func used(b *bytes.Buffer) {
	fmt.Println(os.Args, str.ToUpper(""), rand.Int(), b)
	var f ast.Node
	f = nil
	_ = f
	x := os.Args
	_ = x
}

func str2(os.Signal) {}
