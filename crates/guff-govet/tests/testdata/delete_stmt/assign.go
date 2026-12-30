package unreach

func use(...any) {}

func deleteLines(x, y int, c bool, ch chan int, v any) {
	x = x
	x = x // trailing
	/* leading */ x = x
	/* leading */ x = x /* after */ // trailing
	// above
	x = x
	x = x; y = 1
	y = 1; x = x
	y = 1; x = x; y = 2
	y = 1 /* a */; x = x /* b */; y = 2
	y = 1; /* a */ x = x /* b */
	x = x; // semi
	x = x; use(x)
	x = x; y = y
	{ x = x }
	{ /* a */ x = x /* b */ }
	{ x = x // c
	}
	{ // d
		x = x }
	{ // e
		/* f */ x = x /* g */ }
	/* multi
	line */ x = x
	x = x /* multi
	line */
	if x = x; c {
		use(x)
	}
	if /* a */ x = x /* b */; c {
		use(x)
	}
	for x = x; c; {
		break
	}
	for x = x; c; x = x {
		break
	}
	for ; ; x = x {
		break
	}
	for ; ; /* a */ x = x /* b */ {
		break
	}
	for x = x; ; {
		break
	}
	for /* a */ x = x /* b */; /* c */ c /* d */; /* e */ x = x /* f */ {
		break
	}
	for x = x; c; y = 1 {
		x = x
		break
	}
	for ;c;
	x = x {
		break
	}
	switch x = x; {
	case c:
		x = x
	case !c: x = x
	case y == 1: /* a */ x = x /* b */
	case y == 2: x = x; y = 1
	case y == 3: y = 1; x = x
	case y == 4: x = x }
	switch x = x; v.(type) {
	case int: x = x
	}
	switch x = x; y := v.(type) {
	case int:
		_ = y
	}
	select {
	case x = <-ch: x = x
	case ch <- 1: /* a */ x = x
	case <-ch:
		x = x
	default: x = x
	}
	select { case <-ch: x = x }
	switch { case c: x = x }
	switch { default: use(); x = x }
L:
	x = x
M: x = x
N:
	for {
		x = x
		if c {
			break N
		}
		if c { goto L } else { goto M }
	}
	if c {
		x = x
	} else { x = x }
	if c { x = x } else if x = x; !c { x = x }
	func() { x = x }()
	go func() { x = x; y = 1 }()
	defer func() {
		x = x }()
	x =
		x
	x =
		x; y = 1
	y = 1; x =
		x
	; x = x
	;; x = x ;;
	x = x ;
}

func deleteOneLine(x int) { x = x }

func deleteOneLineComment(x int) { /* a */ x = x /* b */ } // c
