package wsl

type locker interface {
	Lock()
	RLock()
	Begin()
	Unlock()
}

func Lists(mu locker, do func() error, use func(...any)) {
	x := 1

	mu.Lock()
	if x > 0 {
		use(x)
	}

	mu.RLock()
	if x > 0 {
		use(x)
	}

	mu.Begin()
	if x > 0 {
		use(x)
	}

	y := 2
	mu.Unlock()

	err := do()

	if err != nil {
		use(err)
	}

	failure := do()

	if failure != nil {
		use(failure, y)
	}
}
