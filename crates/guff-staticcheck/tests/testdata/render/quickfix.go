package c

import (
	"bytes"
	"fmt"
	"math"
	"strings"
	"time"
)

func gen[A, B any](a A) A { return a }
func apply(f func() bool) bool { return f() }

const K = 3

type S struct{ F any }

func st1017(x int, xs []int, s string, f any) {
	_ = 1 == xs[x*2+1]
	_ = 1+2 == x*2+1
	_ = "a"+"b" != s+"c"
	_ = nil == f
	_ = 1 == gen[int, string](x)
	_ = 1 == func() int { return 1 }()
	_ = true == (x > 1)
	_ = 1 ==
		x
}

func qf1002(x int, xs []int, f any) {
	switch {
	case xs[x*2+1] == 1:
	case xs[x*2+1] == K*2+1, xs[x*2+1] == 7:
	}
	switch {
	case f == 1:
	case f == struct{ A int }{1}:
	case f == [2]int{1, 2}:
	}
	switch {
	case x == 1 || x ==
		2:
	case x == len("abc")*2+1:
	}
	switch {
	case len(xs) == 1:
	case len(xs) == 2:
	}
}

func qf1003(x int, xs []int, f any) {
	if xs[x*2+1] == 1 {
	} else if xs[x*2+1] == K*2+1 {
	}
	if f == 1 {
	} else if f == struct{ A int }{1} {
	}
	if f == 1 {
	} else if f == (struct{ A int }{1}) || f == (struct {
		B int
	}{1}) {
	} else {
	}
}

func qf1004(s string, xs []string, i int) {
	_ = strings.Replace(xs[i*2+1], "a", "b", -1)
	_ = strings.SplitN(s, func() string { return "a" }(), -1)
}

func qf1005(x float64, xs []float64, i int) {
	_ = math.Pow(xs[i*2+1], 2)
	_ = math.Pow(x+1, 2)
	_ = math.Pow(x*x+1, 3)
	_ = math.Pow(x*2, 3)
	_ = math.Pow(x/2, 3)
	_ = math.Pow(-x, 2)
	_ = math.Pow(1, 2) + 1
	_ = math.Pow(x+
		1, 2)
	_ = math.Pow(x*(x+1), 2)
	_ = math.Pow(x-(x-1), 2)
	_ = math.Pow(x+(x+1), 2)
	_ = math.Pow((x), 2)
	_ = math.Pow(xs[(i)], 2)
	_ = math.Pow(x+1, 1)
	_ = math.Pow(x+1, 1) * 2
	_ = math.Pow(x+K*2, 2)
	_ = math.Pow(K*2, 2)
	_ = math.Pow(K+1, 2)
}

func done() bool { return false }

func qf1006(x int, xs []int, p *bool, b, c bool, f any, g float64) {
	for {
		if xs[x*2+1] > x+1 {
			break
		}
	}
	for {
		if b && c {
			break
		}
	}
	for {
		if b || c && x > 1 {
			break
		}
	}
	for {
		if (b || c) && x > 1 {
			break
		}
	}
	for {
		if b && c || x > 1 {
			break
		}
	}
	for {
		if (b) {
			break
		}
	}
	for {
		if (x > 1) {
			break
		}
	}
	for {
		if !b {
			break
		}
	}
	for {
		if !(b && c) {
			break
		}
	}
	for {
		if *p {
			break
		}
	}
	for {
		if f.(bool) {
			break
		}
	}
	for {
		if gen[bool, int](b) {
			break
		}
	}
	for {
		if apply(func() bool { return true }) {
			break
		}
	}
	for {
		if apply(func() bool {
			return true
		}) {
			break
		}
	}
	for {
		if f == struct{ A int }(struct{ A int }{1}) {
			break
		}
	}
	for {
		if x*2+1 == len(xs)/2 && !b {
			break
		}
	}
	for {
		if (x*2+1 == len(xs)/2) == b {
			break
		}
	}
	for {
		if b &&
			c {
			break
		}
	}
	for {
		if <-make(chan bool) {
			break
		}
	}
	for {
		if g < 1 {
			break
		}
	}
	for {
		if x&1 != 0 && (b && !c || g >= 1) {
			break
		}
	}
	for {
		if []bool{true}[x] {
			break
		}
	}
}

func qf1007(x int, xs []int, p *bool, b, c bool, f any) {
	{
		v := false
		if xs[x*2+1] > x+1 {
			v = true
		}
		_ = v
	}
	{
		v := true
		if xs[x*2+1] > x+1 {
			v = false
		}
		_ = v
	}
	{
		v := true
		if b && c || x > 1 {
			v = false
		}
		_ = v
	}
	{
		v := true
		if (b) {
			v = false
		}
		_ = v
	}
	{
		v := true
		if !b {
			v = false
		}
		_ = v
	}
	{
		v := true
		if *p {
			v = false
		}
		_ = v
	}
	{
		v := true
		if f.(bool) {
			v = false
		}
		_ = v
	}
	{
		v := true
		if xs == nil {
			v = false
		}
		_ = v
	}
	{
		v := true
		if []bool{b}[0] {
			v = false
		}
		_ = v
	}
	{
		v := false
		if apply(func() bool {
			return true
		}) {
			v = true
		}
		_ = v
	}
	{
		v := true
		if apply(func() bool { return true }) {
			v = false
		}
		_ = v
	}
	{
		v := true
		if <-make(chan bool) {
			v = false
		}
		_ = v
	}
	{
		v := true
		if gen[bool, int](b) {
			v = false
		}
		_ = v
	}
}

func qf1009(t []time.Time, i int, p *time.Time) {
	_ = t[i*2+1] == t[i+1]
	_ = *p == t[0]
	_ = t[0] == *p
	_ = gen[time.Time, int](t[0]) == time.Now().Add(3*time.Second + 1)
	_ = t[0] ==
		t[1]
	_ = (t[0]) == (t[1])
	_ = t[0] == (time.Time{})
}

func qf1010(b [][]byte, i int) {
	fmt.Println(b[i*2+1])
	fmt.Println(b[0][i+1 : i*2])
	fmt.Println(gen[[]byte, int](b[0]))
	fmt.Println(func() []byte { return nil }())
	fmt.Println((b[0]))
	fmt.Println(append(b[0],
		b[1]...))
}

func qf1012(b []bytes.Buffer, sb *strings.Builder, i int, xs []any, fs []func(int) string) {
	b[i*2+1].WriteString(fmt.Sprintf("%d %d", i*2+1, len(xs)/2+i))
	b[i*2+1].Write([]byte(fmt.Sprintf("%d %d", i*2+1, len(xs)/2+i)))
	sb.WriteString(fmt.Sprintf("%v", xs...))
	sb.WriteString(fmt.Sprint(func() int { return 1 }(), gen[int, string](i)))
	sb.WriteString(fmt.Sprintln())
	sb.WriteString(fmt.Sprintf("%d %d",
		i,
		i+1))
	sb.WriteString(fmt.Sprintf(
		"%v",
		struct{ A int }{i},
	))
	sb.WriteString(fmt.Sprintf("%v", func() int {
		return i
	}()))
	(*sb).WriteString(fmt.Sprintf("%v", struct {
		A int
	}{i}))
	(sb).WriteString(fmt.Sprintf("%v", 1))
}
