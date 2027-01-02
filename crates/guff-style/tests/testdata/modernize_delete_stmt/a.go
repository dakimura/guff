package m

import (
	"errors"
	"io/fs"
	"sync"
)

func use(...any) {}

func forvar(xs []int, c bool) {
	for _, x := range xs {
		x := x
		use(x)
	}
	for _, x := range xs { x := x; use(x) }
	for _, x := range xs { /* a */ x := x /* b */
		use(x)
	}
	for i, x := range xs {
		i := i; x := x // c
		use(i, x)
	}
	for i, x := range xs {
		i, x := i, x
		use(i, x)
	}
	for _, x := range xs {
		if x := x; c {
			use(x)
		}
	}
	for _, x := range xs {
		if /* a */ x := x /* b */; x > 1 {
			use(x)
		}
	}
	for _, x := range xs {
		if x := x; c {
			use(x)
		}
		use()
	}
	for _, x := range xs {
		if x := x + 1; c {
			use(x)
		}
	}
	for _, x := range xs {
		if x := x; c {
			use(x)
		} else { use() }
	}
}

func wg(f func()) {
	var wg sync.WaitGroup
	wg.Add(1)
	go func() {
		defer wg.Done()
		f()
	}()
	wg.Add(1) // one
	go func() { defer wg.Done(); f() }()
	f(); wg.Add(1)
	go func() { /* a */ defer wg.Done() /* b */
		f()
	}()
	wg.Add(1); go func() {
		f()
		wg.Done() }()
	/* l */ wg.Add(1) /* t */
	go func() {
		f(); wg.Done() // done
	}()
	switch { case true: wg.Add(1)
		go func() {
			f()
			wg.Done()
		}()
	}
	wg.Wait()
}

func as(err error) {
	var e *fs.PathError
	if errors.As(err, &e) {
		use(e)
	}
	use(); var e2 *fs.PathError
	if errors.As(err, &e2) {
		use(e2)
	}
	var e3 *fs.PathError // why
	if errors.As(err, &e3) {
		use()
	}
	/* a */ var e4 *fs.PathError; if errors.As(err, &e4) {
		use(e4)
	}
	{ var e5 *fs.PathError
		if errors.As(err, &e5) {
			use(e5)
		}
	}
}
