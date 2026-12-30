// Package sig holds every form govet sigchanyzer tells apart.
package sig

import (
	"os"
	"os/signal"
	sg "os/signal"
)

var sameFile = make(chan os.Signal)

var sameFileParen = (make(chan os.Signal))

var one, two = make(chan os.Signal), make(chan os.Signal, 1)

func pair() (chan os.Signal, chan os.Signal) { return nil, nil }

func mk(n int) chan os.Signal { return make(chan os.Signal, n) }

func mk0() chan os.Signal { return make(chan os.Signal) }

func mks(n ...int) chan os.Signal { return make(chan os.Signal) }

type T struct{ c chan os.Signal }

type sc chan os.Signal

type fake struct{}

func (fake) Notify(c chan<- os.Signal, s ...os.Signal) {}

func shapes(param chan os.Signal, ns []int) {
	signal.Notify(sameFile, os.Interrupt)
	signal.Notify(otherFile, os.Interrupt)
	signal.Notify(sameFileParen)
	signal.Notify(one)
	signal.Notify(two)
	signal.Notify(param)
	signal.Notify(make(chan os.Signal))
	signal.Notify((make)(chan os.Signal))
	signal.Notify((make(chan os.Signal)))
	signal.Notify(mk(1))
	signal.Notify(mk(0x0F))
	signal.Notify(mk(0XAB))
	signal.Notify(mk0())
	signal.Notify(mks(ns...))
	signal.Notify(chan<- os.Signal(param))
	signal.Notify(sc(make(chan os.Signal)))

	a := make(chan os.Signal)
	signal.Notify(a, os.Interrupt)
	signal.Notify((a), os.Interrupt)
	(signal.Notify)(a, os.Interrupt)
	sg.Notify(a)
	fake{}.Notify(a)

	b := (make(chan os.Signal))
	signal.Notify(b)

	var c = make(chan os.Signal)
	signal.Notify(c)
	var d chan os.Signal
	d = make(chan os.Signal)
	signal.Notify(d)
	var e chan os.Signal = make(chan os.Signal)
	signal.Notify(e)
	f, g := make(chan os.Signal), make(chan os.Signal, 1)
	signal.Notify(f)
	signal.Notify(g)
	h, i := pair()
	signal.Notify(h)
	signal.Notify(i)
	j := mk(3)
	signal.Notify(j)
	k := make( /* c */ chan os.Signal /* d */)
	signal.Notify(k)
	l := make(
		chan os.Signal,
	)
	signal.Notify(l)
	n := (make)(chan os.Signal)
	signal.Notify(n)
	o := mk(func() int {
		// comment
		return 1
	}())
	signal.Notify(o)
	t := T{make(chan os.Signal)}
	signal.Notify(t.c)
	a, q := make(chan os.Signal, 1), 1
	signal.Notify(a)
	{
		a := make(chan os.Signal, 1)
		signal.Notify(a)
	}
	{
		a := a
		signal.Notify(a)
	}
	go signal.Notify(a)
	defer signal.Notify(a)
	_ = q

	fn := signal.Notify
	fn(a, os.Interrupt)
	var fn2 = signal.Notify
	fn2(a)
	fn3 := (signal.Notify)
	fn3(a)
	fn4 := fn
	fn4(a)
	pkgFn(a)
	otherFn(a)
	(fn)(a)
	fn5, z := signal.Notify, 1
	fn5(a)
	var fn6 func(chan<- os.Signal, ...os.Signal)
	fn6 = signal.Notify
	fn6(a)
	stop := signal.Stop
	stop(a)
	_ = z
	for r := range []chan os.Signal{nil} {
		_ = r
	}
	switch s := any(a).(type) {
	case chan os.Signal:
		signal.Notify(s)
	}
	mkf := mk
	u := mkf(1)
	signal.Notify(u)
	signal.Notify(mk(mk2[int](1)))
}

func mk2[P any](p P) P { return p }

var pkgFn = signal.Notify
