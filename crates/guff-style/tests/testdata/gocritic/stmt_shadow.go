package gocritic

// builtinShadow is `astwalk.localDefWalker`: parameters, results and the
// receiver of each function with a body, then the `:=` and `var` / `const`
// names of the body. Neither assignments nor declarations are descended into.

type shadowT struct{ n int }

func shadowParams(len int, cap, ok string) (real int, err error) {
	return len, nil
}

func (new shadowT) shadowRecv(copy int) {}

func (shadowT) shadowRecvUnnamed(_ int, min ...int) {}

func shadowGeneric[any int | string](max any) {}

func shadowRange(m map[int]string) {
	for len, cap := range m {
		_, _ = len, cap
	}
	var i, string = 0, ""
	for i, string = range m {
	}
	_, _ = i, string
	for len := range 3 {
		_ = len
	}
	for len := 0; len < 3; len++ {
	}
	for {
		new := 1
		_ = new
		break
	}
}

func shadowFuncLits() {
	func(len int) (cap int) {
		new := 1
		return new
	}(1)
	f := func() {
		len := 1
		_ = len
	}
	f = func() {
		len := 1
		_ = len
	}
	var g = func(copy int) {
		len := 1
		_ = len
	}
	go func() {
		len := 1
		_ = len
	}()
	defer func() {
		if recover := recover(); recover != nil {
			println := 1
			_ = println
		}
	}()
	f()
	g(1)
	shadowTakes(func(append int) {
		append, close := 1, 2
		_, _ = append, close
		var delete, imag = 1, 2
		_, _ = delete, imag
		var h func(len int)
		_ = h
	})
}

func shadowTakes(func(int)) {}

func shadowDecls(v interface{}, ch chan int) {
	var len int
	var cap, x = 1, 2
	var a, copy = shadowPair()
	const true, y = 1, 2
	const (
		iota = 1
		nil
	)
	type string struct{ len int }
	var (
		_     = x
		print = 1
	)
	_, _, _, _, _ = len, cap, copy, a, y
	_, _, _ = true, iota, print
}

func shadowDefines(v interface{}, ch chan int) {
	a, len := 1, 2
	b, len := 2, 3
	new, ok := <-ch
	_, _, _, _, _ = a, b, len, new, ok
	switch string := v.(type) {
	case int:
		_ = string
	}
	switch real := v.(type) {
	default:
		_ = real
		imag := 2
		_ = imag
	}
	select {
	case close := <-ch:
		_ = close
	case delete, ok := <-ch:
		_, _ = delete, ok
	}
	if min := 1; min > 0 {
	} else if max := 2; max > 0 {
	}
	switch any := 1; any {
	}
label:
	for {
		clear := 1
		_ = clear
		break label
	}
	{
		comparable, rune := 1, 2
		_, _ = comparable, rune
	}
	var s struct{ len int }
	s.len = 1
	_ = s
}

func shadowPair() (int, int) { return 1, 2 }

var shadowPkgLit = func(len int) {
	cap := 1
	_ = cap
}
