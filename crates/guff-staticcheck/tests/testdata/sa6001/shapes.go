// Package shapes uses a converted key in every way that decides whether the
// conversion is read by map lookups alone, once with a plain map and once with
// one behind a type parameter.
package shapes

type (
	AS = string
	NS string
)

func it(yield func() bool) { yield() }
func use(*string)          {}

func Plclosure(p map[string]int, k []byte) int {
	s := string(k)
	return func() int { return p[s] }()
}

func Tpclosure[P map[string]int](p P, k []byte) int {
	s := string(k)
	return func() int { return p[s] }()
}

func Plclosureboth(p map[string]int, k []byte) int {
	s := string(k)
	_ = func() int { return p[s] }
	return p[s]
}

func Tpclosureboth[P map[string]int](p P, k []byte) int {
	s := string(k)
	_ = func() int { return p[s] }
	return p[s]
}

func Plinclosure(p map[string]int, k []byte) int {
	return func() int { s := string(k); return p[s] }()
}

func Tpinclosure[P map[string]int](p P, k []byte) int {
	return func() int { s := string(k); return p[s] }()
}

func Plparenwrite(p map[string]int, k []byte) int {
	s := string(k)
	(p[s]) = 1
	return 0
}

func Tpparenwrite[P map[string]int](p P, k []byte) int {
	s := string(k)
	(p[s]) = 1
	return 0
}

func Plrangewrite(p map[string]int, k []byte) int {
	s := string(k)
	for p[s] = range 3 {
	}
	return 0
}

func Tprangewrite[P map[string]int](p P, k []byte) int {
	s := string(k)
	for p[s] = range 3 {
	}
	return 0
}

func Pldead(p map[string]int, k []byte) int {
	s := string(k)
	return len(k)
	return p[s]
}

func Tpdead[P map[string]int](p P, k []byte) int {
	s := string(k)
	return len(k)
	return p[s]
}

func Pldeadother(p map[string]int, k []byte) int {
	s := string(k)
	return p[s]
	println(s)
	return 0
}

func Tpdeadother[P map[string]int](p P, k []byte) int {
	s := string(k)
	return p[s]
	println(s)
	return 0
}

func Plparenindex(p map[string]int, k []byte) int {
	s := string(k)
	return p[(s)]
}

func Tpparenindex[P map[string]int](p P, k []byte) int {
	s := string(k)
	return p[(s)]
}

func Plparenmap(p map[string]int, k []byte) int {
	s := string(k)
	return (p)[s]
}

func Tpparenmap[P map[string]int](p P, k []byte) int {
	s := string(k)
	return (p)[s]
}

func Plvarform(p map[string]int, k []byte) int {
	var s = string(k)
	return p[s]
}

func Tpvarform[P map[string]int](p P, k []byte) int {
	var s = string(k)
	return p[s]
}

func Plvartyped(p map[string]int, k []byte) int {
	var s string = string(k)
	return p[s]
}

func Tpvartyped[P map[string]int](p P, k []byte) int {
	var s string = string(k)
	return p[s]
}

func Plassign(p map[string]int, k []byte) int {
	var s string
	s = string(k)
	return p[s]
}

func Tpassign[P map[string]int](p P, k []byte) int {
	var s string
	s = string(k)
	return p[s]
}

func Pltuple(p map[string]int, k []byte) int {
	n, s := 1, string(k)
	return p[s] + n
}

func Tptuple[P map[string]int](p P, k []byte) int {
	n, s := 1, string(k)
	return p[s] + n
}

func Plparenconv(p map[string]int, k []byte) int {
	s := (string)(k)
	return p[s]
}

func Tpparenconv[P map[string]int](p P, k []byte) int {
	s := (string)(k)
	return p[s]
}

func Plparenconv2(p map[string]int, k []byte) int {
	s := (string(k))
	return p[s]
}

func Tpparenconv2[P map[string]int](p P, k []byte) int {
	s := (string(k))
	return p[s]
}

func Plaliasstr(p map[string]int, k []byte) int {
	s := AS(k)
	return p[s]
}

func Tpaliasstr[P map[string]int](p P, k []byte) int {
	s := AS(k)
	return p[s]
}

func Plnamedstr(p map[string]int, k []byte) int {
	s := NS(k)
	return p[string(s)]
}

func Tpnamedstr[P map[string]int](p P, k []byte) int {
	s := NS(k)
	return p[string(s)]
}

func Plblank(p map[string]int, k []byte) int {
	s := string(k)
	_ = s
	return p[s]
}

func Tpblank[P map[string]int](p P, k []byte) int {
	s := string(k)
	_ = s
	return p[s]
}

func Plblankread(p map[string]int, k []byte) int {
	s := string(k)
	_ = p[s]
	return 0
}

func Tpblankread[P map[string]int](p P, k []byte) int {
	s := string(k)
	_ = p[s]
	return 0
}

func Pladdr(p map[string]int, k []byte) int {
	s := string(k)
	_ = &s
	return p[s]
}

func Tpaddr[P map[string]int](p P, k []byte) int {
	s := string(k)
	_ = &s
	return p[s]
}

func Pladdrlater(p map[string]int, k []byte) int {
	s := string(k)
	n := p[s]
	use(&s)
	return n
}

func Tpaddrlater[P map[string]int](p P, k []byte) int {
	s := string(k)
	n := p[s]
	use(&s)
	return n
}

func Plphi(p map[string]int, k []byte) int {
	s := "x"
	if len(k) > 3 {
		s = string(k)
	}
	return p[s]
}

func Tpphi[P map[string]int](p P, k []byte) int {
	s := "x"
	if len(k) > 3 {
		s = string(k)
	}
	return p[s]
}

func Plphiafter(p map[string]int, k []byte) int {
	s := string(k)
	n := p[s]
	if n > 3 {
		s = "x"
	}
	return p[s]
}

func Tpphiafter[P map[string]int](p P, k []byte) int {
	s := string(k)
	n := p[s]
	if n > 3 {
		s = "x"
	}
	return p[s]
}

func Ploverwrite(p map[string]int, k []byte) int {
	s := string(k)
	n := p[s]
	s = "x"
	println(s)
	return n
}

func Tpoverwrite[P map[string]int](p P, k []byte) int {
	s := string(k)
	n := p[s]
	s = "x"
	println(s)
	return n
}

func Ploverwrite2(p map[string]int, k []byte) int {
	s := string(k)
	n := p[s]
	s = string(k[1:])
	return n + p[s]
}

func Tpoverwrite2[P map[string]int](p P, k []byte) int {
	s := string(k)
	n := p[s]
	s = string(k[1:])
	return n + p[s]
}

func Plloop(p map[string]int, k []byte) int {
	n := 0
	for range 3 {
		s := string(k)
		n += p[s]
	}
	return n
}

func Tploop[P map[string]int](p P, k []byte) int {
	n := 0
	for range 3 {
		s := string(k)
		n += p[s]
	}
	return n
}

func Plloopout(p map[string]int, k []byte) int {
	n := 0
	s := string(k)
	for n < 3 {
		n += p[s]
	}
	return n
}

func Tploopout[P map[string]int](p P, k []byte) int {
	n := 0
	s := string(k)
	for n < 3 {
		n += p[s]
	}
	return n
}

func Plloopself(p map[string]int, k []byte) int {
	n := 0
	s := string(k)
	for n < 3 {
		n += p[s]
		s = s
	}
	return n
}

func Tploopself[P map[string]int](p P, k []byte) int {
	n := 0
	s := string(k)
	for n < 3 {
		n += p[s]
		s = s
	}
	return n
}

func Plloopre(p map[string]int, k []byte) int {
	n := 0
	var s string
	for n < 3 {
		n += p[s]
		s = string(k)
	}
	return n
}

func Tploopre[P map[string]int](p P, k []byte) int {
	n := 0
	var s string
	for n < 3 {
		n += p[s]
		s = string(k)
	}
	return n
}

func Plcommaok(p map[string]int, k []byte) int {
	s := string(k)
	if v, ok := p[s]; ok {
		return v
	}
	return 0
}

func Tpcommaok[P map[string]int](p P, k []byte) int {
	s := string(k)
	if v, ok := p[s]; ok {
		return v
	}
	return 0
}

func Plifinit(p map[string]int, k []byte) int {
	if s := string(k); p[s] > 0 {
		return 1
	}
	return 0
}

func Tpifinit[P map[string]int](p P, k []byte) int {
	if s := string(k); p[s] > 0 {
		return 1
	}
	return 0
}

func Plcopy(p map[string]int, k []byte) int {
	s := string(k)
	t := s
	return p[t]
}

func Tpcopy[P map[string]int](p P, k []byte) int {
	s := string(k)
	t := s
	return p[t]
}

func Plcopy2(p map[string]int, k []byte) int {
	s := string(k)
	t := s
	return p[t] + p[s]
}

func Tpcopy2[P map[string]int](p P, k []byte) int {
	s := string(k)
	t := s
	return p[t] + p[s]
}

func Pltwomaps(p map[string]int, k []byte) int {
	s := string(k)
	q := map[string]bool{}
	if q[s] {
		return 1
	}
	return p[s]
}

func Tptwomaps[P map[string]int](p P, k []byte) int {
	s := string(k)
	q := map[string]bool{}
	if q[s] {
		return 1
	}
	return p[s]
}

func Pldelete(p map[string]int, k []byte) int {
	s := string(k)
	delete(p, s)
	return p[s]
}

func Tpdelete[P map[string]int](p P, k []byte) int {
	s := string(k)
	delete(p, s)
	return p[s]
}

func Plopassign(p map[string]int, k []byte) int {
	s := string(k)
	p[s] += 2
	return 0
}

func Tpopassign[P map[string]int](p P, k []byte) int {
	s := string(k)
	p[s] += 2
	return 0
}

func Plinline(p map[string]int, k []byte) int {
	return p[string(k)]
}

func Tpinline[P map[string]int](p P, k []byte) int {
	return p[string(k)]
}

func Plinlinemix(p map[string]int, k []byte) int {
	s := string(k)
	return p[s] + p[string(k)]
}

func Tpinlinemix[P map[string]int](p P, k []byte) int {
	s := string(k)
	return p[s] + p[string(k)]
}

func Plfield(p map[string]int, k []byte) int {
	type t struct{ s string }
	x := t{string(k)}
	return p[x.s]
}

func Tpfield[P map[string]int](p P, k []byte) int {
	type t struct{ s string }
	x := t{string(k)}
	return p[x.s]
}

func Pldefer(p map[string]int, k []byte) int {
	s := string(k)
	defer func() { recover() }()
	return p[s]
}

func Tpdefer[P map[string]int](p P, k []byte) int {
	s := string(k)
	defer func() { recover() }()
	return p[s]
}

func Pldeferarg(p map[string]int, k []byte) int {
	s := string(k)
	defer println(p[s])
	return 0
}

func Tpdeferarg[P map[string]int](p P, k []byte) int {
	s := string(k)
	defer println(p[s])
	return 0
}

func Plslicek(p map[string]int, k []byte) int {
	s := string(k[1:3])
	return p[s]
}

func Tpslicek[P map[string]int](p P, k []byte) int {
	s := string(k[1:3])
	return p[s]
}

func Pllitk(p map[string]int, k []byte) int {
	s := string([]byte{1, 2})
	return p[s]
}

func Tplitk[P map[string]int](p P, k []byte) int {
	s := string([]byte{1, 2})
	return p[s]
}

func Plconstk(p map[string]int, k []byte) int {
	s := string([]byte("ab"))
	return p[s]
}

func Tpconstk[P map[string]int](p P, k []byte) int {
	s := string([]byte("ab"))
	return p[s]
}

func Plswitch(p map[string]int, k []byte) int {
	switch s := string(k); p[s] {
	case 1:
		return 1
	}
	return 0
}

func Tpswitch[P map[string]int](p P, k []byte) int {
	switch s := string(k); p[s] {
	case 1:
		return 1
	}
	return 0
}

func Plgoto(p map[string]int, k []byte) int {
	s := string(k)
L:
	n := p[s]
	if n > 9 {
		goto L
	}
	return n
}

func Tpgoto[P map[string]int](p P, k []byte) int {
	s := string(k)
L:
	n := p[s]
	if n > 9 {
		goto L
	}
	return n
}

func Plrangefunc(p map[string]int, k []byte) int {
	s := string(k)
	for range it {
		return p[s]
	}
	return 0
}

func Tprangefunc[P map[string]int](p P, k []byte) int {
	s := string(k)
	for range it {
		return p[s]
	}
	return 0
}

func Plinrangefunc(p map[string]int, k []byte) int {
	for range it {
		s := string(k)
		return p[s]
	}
	return 0
}

func Tpinrangefunc[P map[string]int](p P, k []byte) int {
	for range it {
		s := string(k)
		return p[s]
	}
	return 0
}

func Plcmp(p map[string]int, k []byte) int {
	s := string(k)
	if s == "" {
		return 0
	}
	return p[s]
}

func Tpcmp[P map[string]int](p P, k []byte) int {
	s := string(k)
	if s == "" {
		return 0
	}
	return p[s]
}

func Plunused(p map[string]int, k []byte) int {
	s := string(k)
	_ = s
	return 0
}

func Tpunused[P map[string]int](p P, k []byte) int {
	s := string(k)
	_ = s
	return 0
}

func Plpanic(p map[string]int, k []byte) int {
	s := string(k)
	if len(k) == 0 {
		panic(s)
	}
	return p[s]
}

func Tppanic[P map[string]int](p P, k []byte) int {
	s := string(k)
	if len(k) == 0 {
		panic(s)
	}
	return p[s]
}

func Plnested(p map[string]int, k []byte) int {
	q := map[string]map[string]int{}
	s := string(k)
	return q[s][s]
}

func Tpnested[P map[string]int](p P, k []byte) int {
	q := map[string]map[string]int{}
	s := string(k)
	return q[s][s]
}

func Plmethod(p map[string]int, k []byte) int {
	s := string(k)
	return len(s) + p[s]
}

func Tpmethod[P map[string]int](p P, k []byte) int {
	s := string(k)
	return len(s) + p[s]
}

var pkg = func(m map[string]int, k []byte) int { s := string(k); return m[s] }(nil, nil)
