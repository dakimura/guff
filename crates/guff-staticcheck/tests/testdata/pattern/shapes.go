// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package shapes

import (
	"sort"
	"strings"
)

type T struct {
	s []int
	x any
}
type I1 []int
type sl interface{ []int | I1 }

func one[A sl, M map[int]int, P []int](a A, m M, p P, i any) {
	if a != nil {
		for range a {
		}
	}
	if m != nil {
		for range m {
		}
	}
	if p != nil {
		for range p {
		}
	}
	n, off := 3, 1
	for i := 0; i < n; i++ {
		p[i] = p[off+i]
	}
}

func f(t *T, s []int, m map[int]int, c chan int, x any, a, b string, seq func(func(int) bool), n, off int, pa *[9]int, str []string) {
	if s != nil {
		for range s {
		}
	}
	if s != nil {
		{
			for range s {
			}
		}
	}
	if s != nil {
		for range s {
		}
	} else {
	}
	if (s) != (nil) {
		for range (s) {
		}
	}
	if s != nil {
	L:
		for range s {
			continue L
		}
	}
	if seq != nil {
		for range seq {
		}
	}
	if c != nil {
		for range c {
		}
	}
	if t.s != nil {
		for range t.s {
		}
	}
	if nil != s {
		for range s {
		}
	}
	if _, ok := x.(int); ok && x != nil {
	}
	if _, ok := x.(int); x != nil && ok {
	}
	if _, ok := x.(int); (ok) && ((x) != (nil)) {
	} else {
	}
	if _, ok := t.x.(int); ok && t.x != nil {
	}
	var ok bool
	if _, ok = x.(int); ok && x != nil {
	}
	if x != nil {
		if _, ok := x.(int); ok {
		}
	}
	if x != nil {
		{
			if _, ok := x.(int); ok {
			}
		}
	}
	if x != nil {
		if _, ok := x.(int); ok {
		} else {
		}
	} else {
	}
	if x != nil {
		if _, ok := x.(int); ok {
			println()
		}
	} else {
		println()
	}
	if _, ok := x.(int); ok && nil != x {
	}
	_ = s[n:len(s)]
	_ = (s)[n:(len)((s))]
	_ = t.s[n:len(t.s)]
	_ = s[:len(s)]
	_ = s[n:len(s):len(s)]
	_ = strings.ToLower(a) == strings.ToLower(b)
	_ = (strings.ToLower(a)) != (strings.ToLower((b)))
	_ = (strings.ToLower)(a) == strings.ToLower(b)
	_ = strings.ToLower(a) == strings.ToUpper(b)
	_ = strings.ToLower(a+b) == strings.ToLower("x")
	_ = strings.ToLower(a) == "x"
	s = sort.IntSlice(s)
	(s) = (sort.IntSlice((s)))
	str = sort.StringSlice(str)
	for i := 0; i < n; i++ {
		s[i] = s[off+i]
	}
	for i := 0; i < n; i++ {
		{
			(s)[(i)] = (s[(off + i)])
		}
	}
	for i := 0; i < n; i++ {
		pa[i] = pa[off+i]
	}
	var i int
	for i = 0; i < n; i++ {
		s[i] = s[off+i]
	}
}
