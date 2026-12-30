package shapes

import "sync"

type box struct {
	s  S
	ok bool
}

func commaOK(m map[string]S, ch chan S, x any, a []S, ma map[int][2]S) {
	v, ok := m["k"]
	v, ok = <-ch
	v, ok = x.(S)
	var v2, ok2 = m["k"]
	var v3, ok3 = <-ch
	var v4, ok4 S = S{}, S{}
	_, ok5 := m["k"]
	_, _ = x.(sync.Mutex)
	a[0], ok = m["k"]
	v6, ok6 := (m["k"])
	v7, ok7 := ma[1]
	var b box
	b.s, b.ok = (<-ch)
	if _, ok := m["z"]; ok {
		return
	}
	switch _, ok := x.(S); ok {
	}
	select {
	case v8, ok8 := <-ch:
		sink(&v8, ok8)
	case v9 := <-ch:
		sink(&v9)
	case b.s = <-ch:
	}
	switch y := x.(type) {
	case S:
		sink(&y)
	}
	sink(&v, ok, &v2, ok2, &v3, ok3, &v4, &ok4, ok5, &v6, ok6, &v7, ok7, &b)
}

func single(m map[string]S, ch chan S, x any) {
	a := m["k"]
	b := <-ch
	c := x.(S)
	var d S = m["k"]
	m["j"] = m["k"]
	sink(&a, &b, &c, &d, m["k"], <-ch, x.(S))
	ch <- a
}

func ranges(xs []S, m map[string]S, km map[[1]struct{ int }]S, h *box, a [2]S, ch chan S, i int) {
	for _, v := range xs {
		sink(&v)
	}
	for _, v := range m {
		sink(&v)
	}
	for range xs {
	}
	for _, h.s = range xs {
	}
	for _, xs[i+1] = range a {
	}
	for i, m["k"] = range xs {
	}
	for _, (h.s) = range xs {
	}
	var v S
	for _, v = range xs {
	}
	for _, (v) = range xs {
	}
	for v = range ch {
	}
	for v := range ch {
		sink(&v)
	}
	for h.s = range ch {
	}
	for _, *(&v) = range xs {
	}
	for _, _ = range xs {
	}
	for k, v := range func(yield func(S, [2]S) bool) {} {
		sink(&k, &v)
	}
}
