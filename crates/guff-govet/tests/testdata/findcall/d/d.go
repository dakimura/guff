package d

// Conversions whose callee identifier is a type in other ways than a
// package-level named type. With name = Conv each is IsType() and excluded.
type Alias = int

func Generic[Conv any](x Conv) Conv { return Conv(x) }

func local() {
	type Conv int
	_ = Conv(1)
	{
		type Conv = Alias
		_ = Conv(2)
	}
	_ = int(3)
	_ = Alias(4)
	_ = Generic[int](5)
	_ = Generic(6)
}

func value() {
	Conv := func(int) int { return 0 } // a func value named Conv: reported
	_ = Conv(7)
}
