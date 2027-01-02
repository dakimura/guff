// Package loops holds loop variables captured before Go 1.22.
package loops

type kv struct{ i, v int }

func loops(s []int, n int) (out int) {
	for i, v := range s {
		go func() {
			_ = kv{i: 1, v: v}
			_ = kv{}.i
			i := i
			_ = i
		}()
	}
	for i := 0; i < n; i++ {
		defer func() { _ = i }()
	}
	for i := 0; i < n; (i)++ {
		defer func() { _ = i }()
	}
	for i := range s {
		go (func() { _ = i })()
	}
	for i := range s {
		for j := range s {
			go func() { _ = i + j }()
		}
		go func() {
			go func() { out = i }()
		}()
	}
	var k int
	for k = range s {
		go func(k int) { _ = k }(k)
	}
	return k
}

func builtins(max, len int) { min := max; _ = min + len }
