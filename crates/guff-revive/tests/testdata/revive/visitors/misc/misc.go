// Package misc holds calls and types behind parentheses, which revive does not
// look through, next to the plain shape.
package misc

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log"
	"os"
	"runtime"
	"slices"
	"sort"
	"sync"
	"time"
)

var exits = func() { os.Exit(1) }

func exit() {
	os.Exit(1)
	(os.Exit)(1)
	(os.Exit(1))
	flag.NewFlagSet("", flag.ExitOnError)
	flag.NewFlagSet("", (flag.ExitOnError))
	func() { log.Fatal() }()
}

func unreachable() {
	(log.Fatal)()
	log.Fatal()
	fmt.Println()
}

func main2() {
	(os.Exit)(0)
	(os.Exit(0))
	fmt.Println()
}

func sorts(s []int) {
	sort.Ints(s)
	(sort.Ints)(s)
	sort.Slice(s, func(i, j int) bool { sort.Ints(s); return i < j })
	_ = slices.Max(s)
}

func epochs(t time.Time) {
	created := t.Unix()
	made := (t.Unix())
	also := (t.Unix)()
	(created) = t.UnixMilli()
	_, _, _ = created, made, also
}

var (
	errOne   = errors.New("Capitalized message.")
	two      = errors.New("two")
	three    = (errors.New)("Three is here")
	four     = errors.New(("Four is here"))
	five     = (errors.New("five!"))
	errSix   = fmt.Errorf("six: %w.", errOne)
	seven    = fmt.Errorf("Seven\n")
	errEight = fmt.Errorf("static")
	errNine  = (fmt.Errorf)("static")
)

func wrapped() error {
	return errors.New((fmt.Sprintf)("x %d", 1))
}

type (
	first  struct{ a int }
	second (struct{ a int })
)

func keys(ctx context.Context) {
	_ = context.WithValue(ctx, "a", 1)
	_ = (context.WithValue)(ctx, "a", 1)
	_ = context.WithValue(ctx, ("b"), 1)
	runtime.GC()
	(runtime.GC)()
	fmt.Println(func() int { runtime.GC(); return 1 }())
	runtime.GC()
}

func ctxSecond(a int, ctx context.Context)        {}
func ctxParen(a int, ctx (context.Context))       {}
func errFirst() (error, int)                      { return nil, 0 }
func errParen() ((error), int)                    { return nil, 0 }
func byValue(wg sync.WaitGroup)                   {}
func byParen(wg (sync.WaitGroup))                 {}

func (f first) set(n int) first {
	f.a = n
	(f).a = n
	(f.a) = n
	(f) = first{}
	return f
}
func (f (first)) reset() {
	f.a = 0
	(f.a)++
}
func (f (*first)) pointer() { f.a = 1 }

func lookups(m map[string]int, k string) {
	for key := range m {
		if key == k {
			fmt.Println()
		}
	}
	for key := range m {
		if (key) == k {
			fmt.Println()
		}
	}
	for key := range (m) {
		if (key == k) {
			fmt.Println()
		}
	}
}

func groups(wg *sync.WaitGroup) {
	wg.Go(func() { panic("x") })
	wg.Go((func() { panic("x") }))
	(wg.Go)(func() { panic("x") })
	(wg).Go(func() { panic("x") })
	wg.Go(func() { (panic)("x") })
	wg.Go(func() { (log.Panic)("x") })
	wg.Go(func() { log.Panicf("x") })
}

func counters(s []int, p *first) {
	s[0] += 1
	p.a -= 1
	(p.a) += 1
	p.a += (1)
	s[func() int {
		return 0
	}()] += 1
	for _ = range s {
	}
	var i int
	for i, (_) = range s {
		_ = i
	}
}

func times(a, b time.Time, f func(func() time.Time) time.Time) bool {
	return a == b || (a) != b || f(func() time.Time {
		return a
	}) == b
}

func returned() (result int, err error) {
	go func() {
		result = 1
		go func() { err = nil }()
		result := 2
		_ = result
	}()
	go (func() { result = 3 })()
	return
}

func bare(n int, ch chan int) (out int) {
	switch n {
	case 1:
		return
	}
	select {
	case <-ch:
		return
	default:
		_ = func() { return }
		_ = func() (x int) { return }
	}
	if n == 2 {
		return
	} else {
		return
	}
}

var goGroup = func(wg *sync.WaitGroup) { wg.Go(func() { panic("x") }) }

func groupTwice(wg *sync.WaitGroup) {
	wg.Go(func() { panic("x"); log.Panic("x") })
	wg.Go(func() { wg.Go(func() { panic("y") }) })
}
