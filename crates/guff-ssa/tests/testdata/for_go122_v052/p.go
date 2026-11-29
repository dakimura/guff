package p

func use(int) {}

func simple(n int) int {
	s := 0
	for i := 0; i < n; i++ {
		s += i
	}
	return s
}

func multi(n int) int {
	s := 0
	for i, j := 0, n; i < j; i, j = i+1, j-1 {
		s += i * j
	}
	return s
}

func capture(n int) []func() int {
	fs := make([]func() int, n)
	for i := 0; i < n; i++ {
		fs[i] = func() int { return i }
	}
	return fs
}

func partial(n int) []func() int {
	fs := make([]func() int, n)
	for i, j := 0, 0; i < n; i++ {
		j += i
		fs[j%n] = func() int { return i }
	}
	return fs
}

func addr(n int) *int {
	var p *int
	for i := 0; i < n; i++ {
		p = &i
	}
	return p
}

func condCapture(n int) int {
	for i := 0; func() bool { return i < n }(); i++ {
		use(i)
	}
	return 0
}

func postCapture(n int) {
	for i := 0; i < n; i, _ = i+1, func() int { return i }() {
		use(i)
	}
}

func noCond(n int) int {
	for i := 0; ; i++ {
		if i > n {
			return i
		}
	}
}

func noPost(n int) int {
	for i := 0; i < n; {
		i += 2
	}
	return n
}

func assignInit(n int) int {
	var i int
	for i = 0; i < n; i++ {
		use(i)
	}
	return i
}

func noInit(n int) int {
	i := 0
	for ; i < n; i++ {
		use(i)
	}
	return i
}

func cont(n int) int {
	s := 0
	for i := 0; i < n; i++ {
		if i%2 == 0 {
			continue
		}
		if i > 10 {
			break
		}
		s += i
	}
	return s
}

func labeled(n int) int {
	s := 0
L:
	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			if j > i {
				continue L
			}
			if j == 5 {
				break L
			}
			s += j
		}
	}
	return s
}

func mutate(n int) int {
	s := 0
	for i := 0; i < n; i++ {
		i *= 2
		s += i
	}
	return s
}

func blank(n int) int {
	s := 0
	for i, _ := 0, n; i < n; i++ {
		s += i
	}
	return s
}

func onlyReturn(n int) int {
	for i := 0; i < n; i++ {
		return i
	}
	return -1
}

func multiValue(f func() (int, int)) int {
	s := 0
	for a, b := f(); a < b; a++ {
		s += a
	}
	return s
}

func iface(n int) any {
	var r any
	for x := any(0); x != nil; x = nil {
		r = x
	}
	return r
}

// The body always leaves, so for.post is unreachable and blockopt deletes it:
// the φ of an escaping variable loses its back-edge with it.
func escapeReturn(n int) func() int {
	for i := 0; i < n; i++ {
		return func() int { return i }
	}
	return nil
}

func escapeBreak(n int) *int {
	var p *int
	for i, j := 0, 1; i < n; i, j = i+1, j+1 {
		p = &i
		break
	}
	return p
}
