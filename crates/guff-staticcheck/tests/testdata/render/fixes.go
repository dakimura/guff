// Package fixes has shapes whose suggested replacement go/printer lays out:
// it adds the parentheses a precedence needs, spaces a binary operator by its
// depth, and keeps the line breaks between the original operands.
package fixes

import (
	"bytes"
	"fmt"
	"math"
	"strings"
	"time"
)

type pair[K comparable, V any] struct {
	k K
	v V
}

func (p pair[K, V]) ok() bool { return true }

func negated(a, b, c bool, x int, p *bool, xs []int) {
	for {
		if b || c && x > 1 {
			break
		}
		println()
	}
	for {
		if !(a && *p) {
			break
		}
		println()
	}
	for {
		if xs[x*2+1] < x+1 ||
			a {
			break
		}
		println()
	}
	for {
		if (pair[string, int]{"k", 1}).ok() {
			break
		}
		println()
	}
	_ = !(a && (b || x == 1))
	_ = b && !(a || !c)
	_ = !(a &&
		b)
	_ = !!*p
	_ = !(!(a || b))
}

func compared(f any, g func(func() int) bool, a, b bool, p *bool, x int, xs []int) {
	_ = f.(bool) == false
	_ = g(func() int { return 1 }) == false
	_ = (a || b) != true
	_ = *p == true
	_ = 1+2 == x*2+1
	_ = nil == f.(interface{ M() })
	_ = 3 == len([]int{1, 2}[x:])
}

func switches(x int, p *int, s []string) {
	switch {
	case *p == 1:
	case *p == 2, *p == 1+2*3:
	}
	if s[x+1] == "a" {
		println(1)
	} else if s[x+1] == "b" || s[x+1] == "c" {
		println(2)
	} else {
		println(3)
	}
}

func loops(xs, ys []int, zs [][]int, a, b [4]int, q *[4]int, n int) {
	for i := range xs {
		zs[n+1][i] = xs[i]
	}
	for i, v := range a {
		ys[i] = v
	}
	for i, v := range q {
		b[i] = v
	}
	for _, v := range zs[n*2] {
		ys = append(ys, v)
	}
	for _, v := range []int{1, n} {
		ys = append(ys, v)
	}
}

func library(s string, x, y float64, t, u *time.Time, buf **bytes.Buffer, sb *strings.Builder, b bytes.Buffer) {
	_ = math.Pow(x+y, 2)
	_ = math.Pow(-x, 3)
	_ = math.Pow([]float64{1}[0], 2)
	_ = *t == *u
	_ = t.Add(1) == *u
	_ = strings.Index(s[1:], "a"+s) != -1
	_ = strings.IndexRune(s, 'a') < 0
	_ = strings.Replace(s, "a", "b", -1)
	_ = string((*buf).Bytes())
	sb.WriteString(fmt.Sprintf("%d %s", len(s)+1, s[1:]))
	(*buf).Write([]byte(fmt.Sprintln(s, x*y+1)))
}
