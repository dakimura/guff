// Package objects holds names that go/parser and the type checker resolve
// differently, and receivers and callees that are not plain names.
package objects

import "sort"

var other int

type rec struct{ x, y int }

func use(...any) {}

func shadowedKey(x int) map[int]int {
	{
		x := 2
		return map[int]int{x: 1}
	}
}
func fieldKey(x int) rec { return rec{x: 1} }
func fieldKeyShadowed(x int) rec {
	for x := 0; x < 3; x++ {
		return rec{x: 1, y: 2}
	}
	return rec{}
}
func fieldKeyLater(x, y int) rec {
	r := rec{x: 1}
	y := 1
	return rec{x: r.x, y: y}
}
func (x rec) receiverKey() rec { return rec{x: 1} }
func (y rec) receiverKeyShadowed() rec {
	y := 1
	return rec{y: y}
}

type (
	slice  []int
	table  map[string]int
	number int
	alias  = []int
)

func (s slice) grow()          { s = append(s, 1) }
func (t table) reset()         { t = nil }
func (n number) set()          { n = 1 }
func (n number) back() number  { n = 1; return n }

func closes(c interface{ Close() error }, d interface{ closer }) {
	c.Close()
	d.Close()
}

type closer interface{ Close() error }

func sorts(s []int) { sort.Ints(s); sort.Strings(nil) }

func captured(s []int, m map[int]int) (out, n int, _ error) {
	for _ = range s {
		go func() { use(out, len(s), other); s[0]++; use(rec{x: 1}.x, nil) }()
	}
	for _, _ = range s {
		go func() { use(s) }()
	}
	for i, _ := range s {
		go func() { use(i); use(rec{x: n}, rec{y: out}) }()
	}
	for elsewhere = range s {
		go func() { use(elsewhere, fromOther) }()
	}
	for elsewhere = 0; elsewhere < 3; elsewhere++ {
		go func() { use(elsewhere) }()
	}
	for other = 0; other < 3; other++ {
		go func() { use(other) }()
	}
	var x int
	for x = range s {
		go func() { use(rec{x: 1}, map[int]int{x: 1}) }()
	}
	{
		x := 1
		for n = range s {
			go func() { use(rec{x: x}); goto end; end: }()
		}
	}
	for _, v := range m {
		go func() {
			switch v := any(v).(type) {
			case int:
				use(v)
			}
		}()
	}
	return
}

func chains(f func() int, a, b bool) {
	if x := f(); f() > x {
		use(1)
	} else if a {
		use(2)
	} else {
		use(2)
	}
	if a {
		use(1)
	} else if f() > 1 {
		use(2)
	} else {
		use(2)
	}
	if x := f(); f() > x {
		use(1)
	} else if y := f(); y > 1 {
		use(1)
	} else {
		use(1)
	}
}
