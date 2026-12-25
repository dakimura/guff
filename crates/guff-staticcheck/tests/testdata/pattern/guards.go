// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package guards

type T struct {
	m  map[string]int
	s  map[string][]int
	in *T
}

const one = 1

type L []int

func get() map[string]int { return nil }

func idx() string { return "" }

type num interface{ ~int }

func gen[K comparable, V num](m map[K]V, k K, v V) {
	if _, ok := m[k]; ok {
		m[k] += v
	} else {
		m[k] = v
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = 1
	}
}

func appends(t *T, m map[string][]int, l map[string]L, k string, v, w int, vs []int, x []any, sl map[string][][]int, st map[string][]struct{ a int }, pm map[string][]*T) {
	if _, ok := t.s[k]; ok {
		t.s[k] = append(t.s[k], v)
	} else {
		t.s[k] = []int{v}
	}
	if _, ok := m["a"]; ok {
		m["a"] = append(m["a"], v)
	} else {
		m["a"] = []int{v}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], v, w)
	} else {
		m[k] = []int{v, w}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], 1, 2, 3)
	} else {
		m[k] = []int{1, 2, 3}
	}
	if _, ok := l[k]; ok {
		l[k] = append(l[k], v+w)
	} else {
		l[k] = L{v + w}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k])
	} else {
		m[k] = []int{}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], idx2(v))
	} else {
		m[k] = []int{idx2(v)}
	}
	if _, ok := st[k]; ok {
		st[k] = append(st[k], struct{ a int }{1})
	} else {
		st[k] = []struct{ a int }{struct{ a int }{1}}
	}
	if _, ok := st[k]; ok {
		st[k] = append(st[k], struct{ a int }{1})
	} else {
		st[k] = []struct{ a int }{{1}}
	}
	if _, ok := pm[k]; ok {
		pm[k] = append(pm[k], t, t.in)
	} else {
		pm[k] = []*T{t, t.in}
	}
	if _, ok := m[k]; ok {
		{
			m[k] = append(m[k], v)
		}
	} else {
		{
			m[k] = []int{v}
		}
	}
	if _, ok := m[k]; (ok) {
		(m[k]) = (append)((m[k]), (v))
	} else {
		(m[k]) = ([]int{(v)})
	}
	// no:
	if _, ok := m[k]; ok {
		m[k] = append(m[k], v)
	} else {
		m[k] = []int{w}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], vs...)
	} else {
		m[k] = vs
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], vs...)
	} else {
		m[k] = []int{vs[0]}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], v)
	} else {
		m[k] = []int{0: v}
	}
	if _, ok := m[k]; ok {
		m[k] = append(m[k], v)
	} else {
		m[k] = []int{v, v}
	}
	if _, ok := sl[k]; ok {
		sl[k] = append(sl[k], vs)
	} else {
		sl[k] = [][]int{vs}
	}
	if _, ok := sl[k]; ok {
		sl[k] = append(sl[k], [][]int{vs}...)
	} else {
		sl[k] = [][]int{vs}
	}
}

func idx2(int) int { return 0 }

func adds(t, u *T, m map[string]int, f map[string]float64, s map[string]string, k string, v int, ks []string, i int, mm map[string]map[string]int) {
	if _, ok := t.m[k]; ok {
		t.m[k] += v
	} else {
		t.m[k] = v
	}
	if _, ok := m["k"]; ok {
		m["k"] += 4
	} else {
		m["k"] = 4
	}
	if _, ok := m["k"]; ok {
		m["k"]++
	} else {
		m["k"] = 1
	}
	if _, ok := mm["k"]["l"]; ok {
		mm["k"]["l"]++
	} else {
		mm["k"]["l"] = 1
	}
	if _, ok := m[ks[i+1]]; ok {
		m[ks[i+1]]++
	} else {
		m[ks[i+1]] = 1
	}
	if _, ok := t.in.m[k]; ok {
		t.in.m[k]++
	} else {
		t.in.m[k] = 1
	}
	if _, ok := m[k]; ok {
		m[k] += len(k)
	} else {
		m[k] = len(k)
	}
	if _, ok := s[k]; ok {
		s[k] += "x" + k
	} else {
		s[k] = "x" + k
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = +1
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = 0x1
	}
	if _, ok := f[k]; ok {
		f[k]++
	} else {
		f[k] = 1
	}
	if _, ok := m[k]; ok {
		{
			m[k]++
		}
	} else {
		m[k] = (1)
	}
	if v > 0 {
	} else if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = 1
	}
	// no:
	if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = one
	}
	if _, ok := f[k]; ok {
		f[k]++
	} else {
		f[k] = 1.0
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = 2 - 1
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else {
		m[k] = '\x01'
	}
	if _, ok := m[k]; ok {
		m[k] += 1
	} else {
		m[k]++
	}
	if _, ok := m[k]; ok {
		m[k] += 1
	} else {
		m[k] = 0x1
	}
	if _, ok := t.m[k]; ok {
		t.m[k]++
	} else {
		u.m[k] = 1
	}
	if _, ok := t.m[k]; ok {
		u.m[k]++
	} else {
		t.m[k] = 1
	}
	if _, ok := m[k]; ok {
		m[k]--
	} else {
		m[k] = 1
	}
	if _, ok := m[k]; ok {
		m[k] -= v
	} else {
		m[k] = v
	}
	if _, ok := m[k]; ok {
		m[k] = m[k] + v
	} else {
		m[k] = v
	}
	if _, ok := get()[k]; ok {
		get()[k]++
	} else {
		get()[k] = 1
	}
	if _, ok := m[idx()]; ok {
		m[idx()]++
	} else {
		m[idx()] = 1
	}
	if _, ok := m[string(k[1:])]; ok {
		m[string(k[1:])]++
	} else {
		m[string(k[1:])] = 1
	}
	if _, ok := m[k[1:]]; ok {
		m[k[1:]]++
	} else {
		m[k[1:]] = 1
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else if v > 0 {
		m[k] = 1
	}
	if _, ok := m[k]; ok {
		m[k]++
	}
	if _, ok := m[k]; ok {
		m[k]++
	} else {
	}
	if _, ok := m[k]; ok {
		m[k] += v
	} else {
	}
	if _, ok := m[k]; ok {
		m[k], v = m[k]+1, 2
	} else {
		m[k] = v
	}
	if _, ok := m[k]; ok {
		m[k] += v
	} else {
		m[k], v = v, v
	}
	var ok bool
	if _, ok = m[k]; ok {
		m[k]++
	} else {
		m[k] = 1
	}
	if _, ok := m[k]; !ok {
		m[k]++
	} else {
		m[k] = 1
	}
	if _, t.in.b()[0] = m[k]; t.in.b()[0] {
	}
}

func (t *T) b() []bool { return nil }

func shadow(append func([]int, int) []int, m map[string][]int, k string, v int) {
	if _, ok := m[k]; ok {
		m[k] = append(m[k], v)
	} else {
		m[k] = []int{v}
	}
}
