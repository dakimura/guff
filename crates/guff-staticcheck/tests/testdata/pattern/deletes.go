// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package deletes

type T struct {
	m  map[string]int
	in *T
}

type G[K comparable, V any] struct{ m map[K]V }

func (g *G[K, V]) del(k K) {
	if _, ok := g.m[k]; ok {
		delete(g.m, k)
	}
}

func get() map[string]int { return nil }

type key struct{ a, b string }

func deletes(t, u *T, m map[string]int, k string, ks []string, i int, p *map[string]int, mm []map[string]int, ck map[key]int, x any, ik map[int]int, ak map[any]int, fk map[[2]int]int) {
	if _, ok := t.m[k]; ok {
		delete(t.m, k)
	}
	if _, ok := t.in.m[k]; ok {
		delete(t.in.m, k)
	}
	if _, ok := m["a"]; ok {
		delete(m, "a")
	}
	if _, ok := m[ks[0]]; ok {
		delete(m, ks[0])
	}
	if _, ok := get()[k]; ok {
		delete(get(), k)
	}
	if _, ok := mm[i+1][k]; ok {
		delete(mm[i+1], k)
	}
	if _, ok := (*p)[k]; ok {
		delete(*p, k)
	}
	if _, ok := ck[key{"a", k}]; ok {
		delete(ck, key{"a", k})
	}
	if _, ok := ck[key{a: "a", b: k}]; ok {
		delete(ck, key{a: "a", b: k})
	}
	if _, ok := x.(map[string]int)[k]; ok {
		delete(x.(map[string]int), k)
	}
	if _, ok := m[string(k[1:])]; ok {
		delete(m, string(k[1:]))
	}
	if _, ok := ik[-i]; ok {
		delete(ik, -i)
	}
	if _, ok := fk[[2]int{1, 2}]; ok {
		delete(fk, [2]int{1, 2})
	}
	if _, ok := (t.m)[(k)]; (ok) {
		(delete)((t.m), ((k)))
	}
	if _, ok := m[func() string { return "" }()]; ok {
		delete(m, func() string { return "" }())
	}
	if _, ok := m[func(a int) string { return "" }(1)]; ok {
		delete(m, func(a int) string { return "" }(1))
	}
	if _, ok := m[k]; ok {
		{
			delete(m, k)
		}
	}
	if _, ok := m[k]; ok {
		delete(m, k)
	} else {
	}
	if _, ok := m[k]; ok {
		delete(m, k)
	} else {
		// comment
	}
	if _, ok := m[k]; ok {
		delete(m, k) // trailing
	}
	if v := 1; v > 0 {
	} else if _, ok := m[k]; ok {
		delete(m, k)
	}
}

func silent(t, u *T, m map[string]int, k string, ks []string, ik map[int]int) {
	if _, ok := t.m[k]; ok {
		delete(u.m, k)
	}
	if _, ok := m[ks[0]]; ok {
		delete(m, ks[1])
	}
	if _, ok := ik[1]; ok {
		delete(ik, 0x1)
	}
	if _, ok := m["a"]; ok {
		delete(m, `a`)
	}
	if _, ok := m[k]; !ok {
		delete(m, k)
	}
	if _, ok := m[k]; ok {
		delete(m, k)
	} else {
		println()
	}
	if _, ok := m[k]; ok {
		println()
		delete(m, k)
	}
	if _, ok := m[k]; ok {
		delete(m, k)
		;
	}
	var ok bool
	if _, ok = m[k]; ok {
		delete(m, k)
	}
	if _, o := m[k]; ok {
		delete(m, k)
		_ = o
	}
	if _, o := m[k]; ok || o {
		delete(m, k)
	}
	if v, ok := m[k]; ok {
		delete(m, k)
		_ = v
	}
}

func shadowOuter(m map[string]int, k string, ok bool) {
	if _, o := m[func() string { o := ""; return o }()]; ok {
		delete(m, func() string { o := ""; return o }())
	} else if o {
	}
}

func shadow(delete func(map[string]int, string), m map[string]int, k string) {
	if _, ok := m[k]; ok {
		delete(m, k)
	}
}
