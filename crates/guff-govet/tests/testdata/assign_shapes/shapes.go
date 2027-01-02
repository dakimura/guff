// Package shapes holds every form govet assign tells apart.
package shapes

type point struct{ i, j int }

func (p point) get() int { return p.i }

type named map[string]int

type alias = map[string]int

type iface interface{ get() int }

var (
	pkgA, pkgB int
	arr        [4]int
	matrix     [4][4]int
)

func parens(a []int, i int, p *int, s point) {
	a[(i)] = a[i]
	a[(i)] = a[(i)]
	a[((i))] = a[(i)]
	*(p) = *p
	*(p) = *(p)
	(a[i]) = a[i]
	(a[i]) = (a[i])
	((a[i])) = (a[i])
	(s).i = s.i
	i = (i)
}

func literals(i int) {
	arr[point{1, 2}.i] = arr[point{2, 1}.i]
	arr[point{1, 2}.i] = arr[point{1, 2}.i]
	arr[point{i: 1}.i] = arr[point{j: 1}.i]
	arr[[]int{0, 1}[0]] = arr[[]int{0, 1}[0]]
	arr[[]int{0, 1}[0]] = arr[[]int{1, 0}[0]]
	arr[0x1] = arr[1]
	arr[1] = arr[1]
}

func slices(s [][]int, i, j int, x any, n iface) {
	s[i:j][0] = s[i:j][0]
	s[i:j][0] = s[i:][0]
	s[i:j:j][0] = s[i:j:j][0]
	s[i:j:j][0] = s[i:j][0]
	x.(*point).i = x.(*point).i
	x.(*point).i = x.(*point).j
	x = x.(any)
	n = n
}

func maps(m map[string]int, n named, al alias, mm map[string]map[string]int, ms map[string]*point, k string) {
	m[k] = m[k]
	n[k] = n[k]
	al[k] = al[k]
	(n)[k] = (n)[k]
	(n[k]) = (n[k])
	mm[k][k] = mm[k][k]
	mm[k] = mm[k]
	ms[k].i = ms[k].i
	arr[n[k]] = arr[n[k]]
}

func typeParamMaps[M map[string]int, N ~map[string]int, S ~[]int](m M, n N, s S, k string) {
	m[k] = m[k]
	n[k] = n[k]
	s[0] = s[0]
}

func effects(a []int, s point, f func() int, ch chan int, x float64) {
	a[f()] = a[f()]
	a[s.get()] = a[s.get()]
	a[<-ch] = a[<-ch]
	a[len(a)-1] = a[len(a)-1]
	a[(len)(a)-1] = a[(len)(a)-1]
	a[int(x)] = a[int(x)]
	a[(int)(x)] = a[int(x)]
	a[max(1, 2)] = a[max(1, 2)]
	a[-1+2] = a[- 1+2]
	a[1+2] = a[1 + 2]
	a[^0&1] = a[^0&1]
	a[func() int { return 0 }()] = a[func() int { return 0 }()]
	a[len(append(a, 1))] = a[len(append(a, 1))]
	a[*new(int)] = a[*new(int)]
	a[len([]func(){func() { f() }})] = a[len([]func(){func() { f() }})]
	a[len([]func(){func() { f() }})] = a[len([]func(){func() { f(); f() }})]
	a[len([]struct{ x int }{})] = a[len([]struct{ x int }{})]
	a[len([]struct{ x int }{})] = a[len([]struct{ y int }{})]
	a[len(struct {
		x [2]int // one
	}{}.x)] = a[len(struct {
		x [2]int // one
	}{}.x)]
	a[len(struct {
		x [2]int // one
	}{}.x)] = a[len(struct {
		x [2]int // two
	}{}.x)]
	a[len(struct {
		x [2]int // one
	}{}.x)] = a[len(struct {
		x [2]int
	}{}.x)]
}

func lines(a []int, s *point, i int) {
	a[
		i] = a[i]
	a[
		i] = a[
		i]
	s.
		i = s.i
	s.i = s.
		i
	a[i+
		1] = a[i+1]
	a[ /* here */ i] = a[i]
	matrix[i][ i ] = matrix[i][i]
}

func generic[T any](v T) T { return v }

func funcs(g func(int) int, h func(string) string) {
	g = generic[int]
	g = g
	h = h
	_, _ = g, h
	_ = _x
}

var _x int

func partial(x, y, z, b, c int) {
	x, y, z = x, b, z
	x, y, z = x, y, b
	x, y, z = b, y, z
	x, y, z = b, y, c
	x, y, z = x, y, z
	x, y = x, b
	x, y = b, y
	x, y = y, x
	x /* 1 */, y /* 2 */, z /* 3 */ = x /* 4 */, b /* 5 */, z /* 6 */
	x,
		y,
		z = x,
		b,
		z
	(x), y = (x), b
	x, (y) = b, (y)
	x, y, z, b = x, y, c, b
	x, y, z, b = z, y, c, b
	x, pkgA = b, pkgA
	pkgB, x = pkgB, b
	_, _, _ = x, y, z
}
