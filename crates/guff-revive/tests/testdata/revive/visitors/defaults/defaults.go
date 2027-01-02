// Package defaults is linted with the rule set golangci-lint runs by default.
package defaults

import (
	"errors"
	"fmt"
)

func commented(n int) {
	switch n {
	case 1:
		fallthrough // on purpose
	case 2:
		// on purpose
		fallthrough
	case 3:
		fallthrough
	case 4:
		fmt.Println()
	}
}

func multi() (int, int) { return 1, 2 }

func assigned() {
	x, len := multi()
	x, cap := 1, 2
	len, x = 1, 2
	print, real, y := 1, 2, 3
	_, _, _, _, _, _ = x, len, cap, print, real, y
	for new := range 3 {
		_ = new
	}
	for i, copy := range []int{} {
		_, _ = i, copy
	}
	var (
		append, close = 1, 2
	)
	_, _ = append, close
}

func newer() {
	clear, max := 1, 2
	min := 3
	_, _, _ = clear, max, min
}

var (
	_ = errors.New("one\n")
	_ = errors.New("two\x21")
	_ = errors.New(`three
`)
	_ = errors.New("Ünter")
	_ = errors.New("ID is upper")
	_ = errors.New("I am one letter")
	_ = errors.New("A")
	_ = errors.New("")
	_ = fmt.Errorf("four."+"x")
	_ = errors.New("X"+"five.")
	_ = errors.New("Http: six")
)
