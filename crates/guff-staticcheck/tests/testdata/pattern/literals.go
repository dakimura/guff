// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package literals

import (
	"errors"
	"fmt"
	"html/template"
	"net/url"
	"sort"
	tt "text/template"
	"time"
)

type SS = sort.StringSlice

const zero, one = 0, 1

type hasQ struct{ u *url.URL }

func (hasQ) Query() url.Values { return nil }

func f(s []int, x, y int, fl float64, c chan int, u *url.URL, v url.URL, h hasQ, t time.Time, p *int, strs []string, b bool, m map[string]int) {
	_ = append(s)
	_ = (append)((s))
	_ = &*p
	_ = &(*p)
	_ = *&x
	_ = *(&x)
	_ = 1 / 2
	_ = (1) / (2)
	_ = 1 / -2
	_ = 1 / 2.0
	_ = one / 2
	_ = +1 / +3
	_ = len(s) < 0
	_ = 0 > cap(s)
	_ = (0) > (len)((s))
	_ = len(s) < -0
	_ = len(s) < zero
	_ = len(s) < 0.0
	_ = len(s) < 0x0
	_ = x % 1
	_ = (x) % (1)
	_ = x % one
	_ = x % +1
	_ = !!b
	_ = !(!b)
	_ = !(!(!b))
	_ = &x == nil
	_ = (&x) != (nil)
	_ = nil == &x
	_ = -0.0
	_ = -(0.0)
	_ = -float64(0)
	_ = -float32(0.0)
	_ = float64(-0)
	_ = float64(-(0))
	_ = float64(-0.0)
	_ = -0.00
	_ = -(float64)(0)
	_ = errors.New(fmt.Sprintf("a %d", x))
	_ = (errors.New)((fmt.Sprintf)("a %d", x))
	_ = errors.New(fmt.Sprintf("a"))
	_ = t.Sub(time.Now())
	_ = (t.Sub)((time.Now()))
	_ = time.Now().Sub(time.Now())
	u.Query().Add("a", "b")
	(u.Query()).Set("a", "b")
	(u).Query().Del("a")
	(u.Query().Del)("a")
	v.Query().Add("a", "b")
	h.u.Query().Add("a", "b")
	h.Query().Add("a", "b")
	(*u).Query().Add("a", "b")
	go u.Query().Add("a", "b")
	defer u.Query().Del("a")
	_ = u.Query().Get("a")
	tt.New("").Parse("{{.A")
	template.New("").Parse("{{end}}")
	strs = sort.StringSlice(strs)
	strs = SS(strs)
	strs = (sort.StringSlice)(strs)
	ss := sort.StringSlice(strs)
	ss = sort.StringSlice(ss)
	_ = ss
	_ = <-c
	_, _ = <-c
	x, _ = <-c
	x, _ = (<-c)
	(_) = (<-c)
	(x), (_) = <-c
	y2, _ := <-c
	_ = y2
	if 1 == x {
	}
	if (1) == x {
	}
	if 1+1 != x {
	}
	if one == x {
	}
	if 1 == 2 {
	}
	if "a" == strs[0] {
	}
	if nil == p {
	}
	if -1 == x {
	}
	if (x) == 1 {
	}
	if 'a' == rune(x) {
	}
	if (func() int { return 1 })() == x {
	}
}

func shadowed(float64 func(int) int) int { return float64(-0) }

type hasSub struct{}

func (hasSub) Sub(time.Time) int { return 0 }

func subs(h hasSub, p *time.Time, ts []time.Time, a any) {
	_ = h.Sub(time.Now())
	_ = p.Sub(time.Now())
	_ = ts[0].Sub(time.Now())
	_ = a.(time.Time).Sub(time.Now())
	_ = p.Add(1 + 2).Sub(time.Now())
}
