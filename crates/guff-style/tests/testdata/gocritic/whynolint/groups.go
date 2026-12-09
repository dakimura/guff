package wnl

// first line fine
// second line fine
//nolint:unused // explained
func g1() {}

//nolint:unused // explained
//nolint:errcheck
func g2() {}

//nolint:errcheck
//nolint:unused // explained
func g3() {}

/* block */ //nolint:unused
func g4() {}

//nolint:unused /* block */
func g5() {}

func g6() {
	//nolint:ineffassign
	z := 1
	_ = z

	/*
	   nolint:ineffassign
	*/
	w := 2
	_ = w
}

//nolint:unused //   
func g7() {}

//nolint:unused // // nested
func g8() {}

//nolint:unused	// tab before reason
func g9() {}

//nolint: unused
func g10() {}

//Nolint:unused
func g11() {}

//nolint:all // reason
//nolint:errcheck
func g12() {}

/* a */ /* b */
//nolint:unused
func g13() {}

// x
/* y */
//nolint:unused
func g14() {}
