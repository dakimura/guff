package failed

type H struct{ c int }

func (H) Error() string { return "" }

type TB interface{ Fatalf(string, ...any) }

func get() (int, error) { return 0, nil }

func a(t TB) {
	_, err := get()
	if err, ok := err.(H); ok {
		if err.c != 1 {
			t.Fatalf("a %v", err)
		}
	} else {
		t.Fatalf("b %v", err)
	}
}

func b(t TB, err error) {
	for i := 0; i < 2; i++ {
		if err, ok := err.(H); ok {
			_ = err
		} else {
			t.Fatalf("b %v", err)
		}
	}
	func() {
		_, err := get()
		if err, ok := err.(H); !ok {
			t.Fatalf("x")
		} else {
			t.Fatalf("b %v", err.Error())
		}
		if err, ok := err.(H); ok {
			t.Fatalf("x")
		} else if err.c == 2 || err.Error() == "" {
			t.Fatalf("b %v", err.Error())
		}
	}()
}
