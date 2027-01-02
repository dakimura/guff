package a

func f(g func(int, int)) {
	g(
		1, 2,
	)
	go g(
		1, 2,
	)
	defer g(
		1, 2,
	)
	defer func() {
		g(
			1, 2,
		)
	}()
}
