// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package nilchecks

import "math"

type T struct {
	s []int
	m map[string][]int
}

const (
	fzero = 0.0
	fone  = 1.0
	czero = '\x00'
	tz    int = 0
	big   = 1 << 40
	str   = "a"
)

func get() []int { return nil }

type S []int
type arr interface{ ~[]int | ~[]string }
type mix interface{ ~[]int | ~map[int]int }
type mix2 interface{ ~map[int]int | ~[]int }
type single interface{ map[int]int }

func gen[A arr, M mix, N mix2, O single, E any](a A, m M, n N, o O, e []E) []bool {
	return []bool{
		a == nil || len(a) == 0,
		m == nil || len(m) == 0,
		n == nil || len(n) == 0,
		o == nil || len(o) == 0,
		e == nil || len(e) == 0,
	}
}

func f(t *T, s []int, m map[string][]int, k string, ss [][]int, i int, x any, p *[]int, pa *[4]int, ms S, c chan int, mp map[*int][]int, mi map[[2]int][]int, pt **T) []bool {
	return []bool{
		t.s == nil || len(t.s) == 0,
		m[k] == nil || len(m[k]) == 0,
		m["a"] == nil || len(m["a"]) == 0,
		t.m["a"] != nil && len(t.m["a"]) > 0,
		ss[0] == nil || len(ss[0]) == 0,
		ss[i+1] == nil || len(ss[i+1]) == 0,
		ss[-i] == nil || len(ss[-i]) == 0,
		ss[len(s)] == nil || len(ss[len(s)]) == 0,
		s[1:] == nil || len(s[1:]) == 0,
		s[:i] == nil || len(s[:i]) == 0,
		s[:i] == nil || len(s[:i:i]) == 0,
		x.([]int) == nil || len(x.([]int)) == 0,
		x.(S) == nil || len(x.(S)) == 0,
		x.([]int) == nil || len(x.(S)) == 0,
		*p == nil || len(*p) == 0,
		(*p) == nil || len(*p) == 0,
		(*pt).s == nil || len((*pt).s) == 0,
		S(s) == nil || len(S(s)) == 0,
		get() == nil || len(get()) == 0,
		mp[&i] == nil || len(mp[&i]) == 0,
		mi[[2]int{1, 2}] == nil || len(mi[[2]int{1, 2}]) == 0,
		pa != nil && len(pa) > 0,
		ms == nil || len(ms) == 0,
		c != nil && len(c) != 0,
		(s) == (nil) || (len)((s)) == (0),
		nil == s || len(s) == 0,
		s == nil || 0 == len(s),
		s != nil && len(s) == fone,
		s == nil || len(s) == fzero,
		s == nil || len(s) < fone,
		s == nil || len(s) < fzero,
		s == nil || len(s) == czero,
		s == nil || len(s) == tz,
		s == nil || len(s) < big,
		s == nil || len(s) == 0.0,
		s == nil || len(s) < 0.0,
		s == nil || len(s) < 1.0,
		s == nil || len(s) == '\x00',
		s == nil || len(s) == 0x0,
		s == nil || len(s) == 00,
		s == nil || len(s) < math.MaxInt8,
		s == nil || len(s) < -1,
		s == nil || len(s) == -0,
		s == nil || len(s) == 1-1,
		s != nil && len(s) > -1,
		[]int{1} == nil || len([]int{1}) == 0,
		func() []int { return nil }() == nil || len(func() []int { return nil }()) == 0,
		s == nil && len(s) == 0,
		s != nil || len(s) != 0,
		s != nil && len(ms) != 0,
	}
}

func shadow(len func([]int) int, s []int) bool { return s == nil || len(s) == 0 }

func chain(s []int, a bool) []bool {
	return []bool{
		a && s != nil && len(s) > 0,
		s != nil && len(s) > 0 && a,
		a && (s != nil && len(s) > 0),
	}
}
