// Forms the pattern language decides on. Every finding in the golden is
// golangci-lint 2.16.0's own.

package loops

type I = int
type T struct{ a, b []int }
type N []int

func f(a, b []int, c [4]int, d *[4]int, e []I, t, u *T, n N, m map[string][]int, k string, x any, arr [][]int, p *[]int) {
	for i := range a {
		{
			b[i] = a[i]
		}
	}
	for i, v := range a {
		{
			(b)[(i)] = (v)
		}
	}
	for i := 0; i < len(a); i++ {
		b[i] = a[i]
	}
	for i := range (a) {
		b[i] = a[i]
	}
	for i := 0x0; (i) < (len)((a)); (i)++ {
		b[i] = a[i]
	}
	const z = 0
	for i := z; i < len(a); i++ {
		b[i] = a[i]
	}
	for i := range a {
		e[i] = a[i]
	}
	for i := range t.a {
		u.b[i] = t.a[i]
	}
	for i := range c {
		d[i] = c[i]
	}
	for i := range d {
		a[i] = d[i]
	}
	for i := range arr[0] {
		m[k][i] = arr[0][i]
	}
	for i, v := range a[1:] {
		b[i] = v
	}
	for i := range x.([]int) {
		b[i] = x.([]int)[i]
	}
	for i := range *p {
		b[i] = (*p)[i]
	}
	for i := range a {
		a[i] = a[i]
	}
	for i := range a {
		arr[i][i] = a[i]
	}
	for i, _ := range a {
		b[i] = a[i]
	}
	for _, v := range a {
		{
			b = append(b, v)
		}
	}
	for _, v := range t.a {
		u.b = append(u.b, v)
	}
	for _, v := range a {
		m["x"] = append(m["x"], v)
	}
	for i := range a {
		b = append(b, a[i])
	}
	for i := range t.a {
		v := t.a[i]
		b = append(b, v)
	}
	for i := range a {
		{
			v := a[i]
			b = append(b, v)
		}
	}
	for i := range a {
		v := a[i]
		{
			b = append(b, v)
		}
	}
	for i, v := range a {
		_ = i
		b = append(b, v)
	}
	for _, v := range a {
		e = append(e, v)
	}
	for _, v := range n {
		b = append(b, v)
	}
	for _, v := range c {
		b = append(b, v)
	}
	var v int
	for _, v = range a {
		b = append(b, v)
	}
	var i int
	for i = range a {
		b = append(b, a[i])
	}
	for i := range a {
		v = a[i]
		b = append(b, v)
	}
	for _, v := range a {
		b = append(b, v, v)
	}
	for _, v := range a {
		b = append(a, v)
	}
	for _, v := range a {
	L:
		b = append(b, v)
		if false {
			goto L
		}
	}
	_ = i
}

func gen[S ~[]E, E any](a, b S, c []E) {
	for i := range a {
		b[i] = a[i]
	}
	for i := range a {
		c[i] = a[i]
	}
	for _, v := range a {
		b = append(b, v)
	}
	for _, v := range a {
		c = append(c, v)
	}
}
