//exhaustive:ignore foo

package a //exhaustive:ignore foo

func f0() {
	_ = map[K]V{}
}

//exhaustive:ignore foo

//exhaustive:ignore b0
var (
	//exhaustive:ignore b1
	_ = map[K]V{} //exhaustive:ignore b1.1
	//exhaustive:ignore b2
	_ = map[K]V{}
	//exhaustive:ignore foo

	//exhaustive:ignore foo

	_ = map[K]V{}
	//exhaustive:ignore foo

	//exhaustive:ignore b3
	_ = map[K]V{}

	_ = func() {
		f(map[K]V{})
	}
)

//exhaustive:ignore foo

func f1() {
	//exhaustive:ignore foo

	//exhaustive:ignore a0
	_ = map[K]V{}

	//exhaustive:ignore a1
	_ = map[K]V{ //exhaustive:ignore foo
	}

	//exhaustive:ignore foo

	//exhaustive:ignore a2
	//
	//exhaustive:ignore a2+continued
	//
	_ = map[K]V{}

	//exhaustive:ignore a3
	_ = map[K]V{
		0: func() {
			//exhaustive:ignore foo

			//exhaustive:ignore a4
			_ = map[K]V{} //exhaustive:ignore foo

			//exhaustive:ignore foo
		},
	}

	_ = map[K]V{
		0: func() {
			//exhaustive:ignore a5
			_ = map[K]V{}
		},
	}

	//exhaustive:ignore foo
	for {
		//exhaustive:ignore foo
	}

	//exhaustive:ignore foo

	_ = map[K]V{}

	//exhaustive:ignore a6
	_ = map[K]V{}

	//exhaustive:ignore foo
}

func f2() {
	//exhaustive:ignore a7
	_ = map[K]V{}
}

func f3() {
	/* a8 */ _ = map[K]V{}

	//exhaustive:ignore a9
	//exhaustive:ignore a9+continued
	/* a9.1
	 * a9.1+continued */_ = map[K]V{}

	//exhaustive:ignore a10
	/* a10.1 */_ = map[K]V{}

	_ = 0 //exhaustive:ignore foo
	_ = map[K]V{}
}

//exhaustive:ignore foo
func f4() { //exhaustive:ignore foo
	_ = map[K]V{}
	//exhaustive:ignore foo
} //exhaustive:ignore foo

//exhaustive:ignore foo
func f5() {
	_ = map[K]V{}
} //exhaustive:ignore foo

func f6() {
	//exhaustive:ignore Comment a11 should be associated only with the first
	//exhaustive:ignore of these composite literals.

	//exhaustive:ignore a11
	_ = map[K]V{}; _ = map[K]V{}
}

//exhaustive:ignore foo

type K int

const (
	K0 K = iota
	K1
)

type V = any

func f(...any) {}
