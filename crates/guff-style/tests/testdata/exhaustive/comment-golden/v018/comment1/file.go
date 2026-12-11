//exhaustive:ignore foo

package a //exhaustive:ignore foo

func f0() {
	switch e {
	}
}

//exhaustive:ignore foo

func f1() {
	//exhaustive:ignore foo

	//exhaustive:ignore a0
	switch e {
	}

	//exhaustive:ignore a1
	switch e { //exhaustive:ignore foo
	//exhaustive:ignore foo
	}

	//exhaustive:ignore foo

	//exhaustive:ignore a2
	//
	//exhaustive:ignore a2+continued
	//
	switch e {
	}

	//exhaustive:ignore a3
	switch e {
	case A:
		//exhaustive:ignore foo

		//exhaustive:ignore a4
		switch e {
		} //exhaustive:ignore foo

		//exhaustive:ignore foo
	}

	switch e {
	case A:
		//exhaustive:ignore a5
		switch e {
		}
	}

	//exhaustive:ignore foo
	for {
		//exhaustive:ignore foo
	}

	//exhaustive:ignore foo

	switch e {
	}

	//exhaustive:ignore a6
	switch e {
	}

	//exhaustive:ignore foo
}

func f2() {
	//exhaustive:ignore a7
	switch e {
	}
}

func f3() {
	/* a8 */ switch e {
	}

	//exhaustive:ignore a9
	//exhaustive:ignore a9+continued
	/* a9.1
	 * a9.1+continued */switch e {
	}

	//exhaustive:ignore a10
	/* a10.1 */switch e {
	}

	_ = 0 //exhaustive:ignore foo
	switch e {
	}
}

//exhaustive:ignore foo
func f4() { //exhaustive:ignore foo
	switch e {
	}
	//exhaustive:ignore foo
} //exhaustive:ignore foo

//exhaustive:ignore foo
func f5() {
	switch e {
	}
} //exhaustive:ignore foo

func f6() {
	//exhaustive:ignore comment a11 should be associated only with the first
	//exhaustive:ignore of these switches.

	//exhaustive:ignore a11
	switch e {}; switch e {}
}

//exhaustive:ignore foo

type E int

const (
	A E = iota
	B
)

var e E
