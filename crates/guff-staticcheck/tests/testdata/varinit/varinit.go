// Package varinit has what staticcheck's IR checks report inside the
// initializers of package variables, which only go/ir's list of functions has.
package varinit

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"os/signal"
	"regexp"
	"sort"
	"strings"
	"sync"
	"testing"
	"time"
)

func f() int { return 1 }

var v = func() int {
	x := f()
	x = 2
	return x
}

var arr = []func(){
	func() {
		x := f()
		x = f()
		_ = x
		fmt.Printf("%d")
	},
}

var _ = describe("x", func() {
	x := f()
	x = f()
	fmt.Sprintf("a")
	defer os.RemoveAll(os.TempDir())
	_ = x
	var mu sync.Mutex
	mu.Lock()
	defer mu.Lock()
	for {
		if x > 1 {
		}
		break
	}
})

func describe(string, func()) bool { return true }

type T struct{ F func(*testing.T) }

var tests = []T{{F: func(t *testing.T) {
	var m map[string]int
	m["a"] = 1
	go func() { t.FailNow() }()
	xs := []int{}
	xs = append(xs, 1)
	c := make(chan int)
	if c == nil {
	}
}}}

func rec(n int) int { return rec(n) }

var g = func(p int) { p = 3; fmt.Println(p) }

var s = fmt.Sprintf("%d")

func _() {
	x := f()
	x = f()
	fmt.Printf("%d")
	_ = x
}

func (T) _() {
	x := f()
	x = f()
	fmt.Printf("%d")
	_ = x
}

type E struct{}

func (*E) Error() string { return "" }

func ge() error { println(); return (*E)(nil) }

var cmp, cmp2 = ge() == nil, func() bool { e := ge(); return e != nil }()

var once = sync.OnceValue(func() int {
	x := f()
	x = f()
	return x
})()

func generic[P any]() func() {
	return func() { x := f(); x = f(); _ = x }
}

var re = regexp.MustCompile("[")

var res = map[string]*regexp.Regexp{
	"a": regexp.MustCompile("("),
	"b": regexp.MustCompile("b"),
}

var _ = fmt.Errorf("Bad thing.")

var errs = []error{errors.New("Capital"), errors.New("ends.")}

var (
	d1, _ = time.Parse("01/02/2006x15", "")
	n     = strings.Replace("a", "b", "c", 0)
)

type W struct{ b []byte }

var wr = func(w W, b []byte) (int, error) {
	b[0] = 1
	w.b = nil
	return 0, nil
}

type Wr struct{}

func (Wr) Write(b []byte) (int, error) {
	func() { b[0] = 1 }()
	return 0, nil
}

var loop = func() {
	i := 0
	for j := 0; i < 10; j++ {
	}
	for {
	}
}

var fin = func() {
	m := map[string]int{}
	bs := []byte("a")
	k := string(bs)
	_ = m[k]
	for range time.Tick(time.Second) {
		return
	}
	var err error
	json.Unmarshal(nil, m)
	if err != nil {
	}
	c := make(chan os.Signal)
	signal.Notify(c)
	sort.Slice(3, nil)
	defer func() {
		for {
			defer println()
		}
	}()
	t := time.NewTimer(1)
	if !t.Reset(1) {
		<-t.C
	}
	select {
	case <-c:
	default:
	}
	http.Handle("/", nil)
}

var retErr = func() (error, int) { return nil, 1 }

var assertion = func(i interface{ M() int }) {
	_ = i.(interface{ M() string })
}

var iface = struct {
	run func(args []string) error
}{
	run: func(args []string) error {
		buf := bytes.Buffer{}
		args = append(args, "x")
		err := errors.New("x")
		if err = ge(); err != nil {
			return err
		}
		_ = buf
		return nil
	},
}

var nested = func() func() {
	return func() {
		go func() {
			x := f()
			x = f()
			println(x)
		}()
	}
}()

var typed = [...]struct {
	name string
	f    func(int) int
}{
	{"a", func(n int) int { n = 1; return n }},
	{"b", func(n int) int { return n }},
}

var ptr = &struct{ f func() }{f: func() {
	var p *int
	if p == nil {
		println(*p)
	}
	s := []int{1}
	for _, v := range s {
		println(v)
		v = 2
	}
}}
