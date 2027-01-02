// Package chans builds channels through type parameters whose terms differ
// only in direction. `make(D, 0)` is valid for them: the common underlying
// type is the more restricted channel. When the checker rejected it, the
// package was ill-typed and every finding below disappeared.
package chans

import "os"

type (
	named1 chan int
	named2 chan int
	recv1  <-chan int
	recv2  <-chan int
)

func fail() error { return os.ErrClosed }

func recvLast[D chan int | <-chan int]() D {
	fail()
	return make(D, 0)
}

func recvFirst[D <-chan int | chan int](n int) D {
	d := make(D, n)
	fail()
	last := 0
	for x := range d {
		last = x
	}
	last = 1
	_ = last
	last = 2
	return d
}

func sendLast[D chan int | chan<- int]() D {
	d := make(D)
	if d == nil {
		return nil
	}
	d <- 1
	close(d)
	fail()
	return d
}

func sameNamed[D named1 | named2](unused int) D {
	d := make(D, 1)
	d <- 1
	v := <-d
	v = 2
	_ = v
	return d
}

func sameRecv[D recv1 | recv2](p *int) (D, int) {
	d := make(D)
	if p == nil {
		return d, *p
	}
	select {
	case x := <-d:
		return d, x
	default:
	}
	return d, len(d) + cap(d)
}

func mixedNamed[D named1 | recv1 | recv2]() int {
	d := make(D)
	v, ok := <-d
	if v == v {
		ok = true
	}
	_ = ok
	return v
}

func closure[D chan int | <-chan int](p *int) func() D {
	return func() D {
		fail()
		if p == nil {
			_ = *p
		}
		return make(D, 2)
	}
}

// Use keeps the functions referenced and instantiates them.
func Use(p *int) {
	_ = recvLast[<-chan int]()
	_ = recvFirst[chan int](1)
	_ = sendLast[chan<- int]()
	_ = sameNamed[named1](1)
	_, _ = sameRecv[recv2](p)
	_ = mixedNamed[named1]()
	_ = closure[chan int](p)()
}
