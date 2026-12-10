//exhaustive:ignore Note: This file is a modified copy of the testdata file in
//exhaustive:ignore package mapliteral/commentassoc.

package a

func f1() {
	type t1 int

	const (
		x0 t1 = iota
		x1
	)

	/* GenDecl */

	var (
		_ = map[t1]bool{x0: true}
		_ = map[t1]bool{x1: true}
	)

	//exhaustive:ignore a0
	var (
		_ = map[t1]bool{x0: true}
		_ = map[t1]bool{x1: true}
	)

	var _ = map[t1]bool{x0: true}

	//exhaustive:ignore a1
	var _ = map[t1]bool{x0: true}

	/* ValueSpec */

	var (
		_ = map[t1]bool{x0: true}
		_ = map[t1]bool{x1: true}
	)
	var (
		//exhaustive:ignore a2
		_ = map[t1]bool{x0: true}
		_ = map[t1]bool{x1: true}
	)

	/* AssignStmt, with assignment operator */

	_ = map[t1]bool{x0: true}

	//exhaustive:ignore a3
	_ = map[t1]bool{x0: true}

	/* AssignStmt, with DEFINE operator */

	tmp1 := map[t1]bool{x0: true}

	//exhaustive:ignore a4
	tmp2 := map[t1]bool{x0: true}
	_ = tmp1
	_ = tmp2

	/* AssignStmt variations */

	f := func(...any) any { return struct{}{} }

	//exhaustive:ignore a5
	_ = map[t1]bool{x0: true}[x0]

	//exhaustive:ignore a6
	_ = &map[t1]bool{x0: true}

	//exhaustive:ignore a7
	_ = f(nil, []int{0}, map[t1]bool{x0: true}, nil)

	/* CallExpr, not supported */

	//exhaustive:ignore foo
	f(nil, []int{0}, map[t1]bool{x0: true}, nil)

	/* ReturnStmt, not supported */

	tmp3 := func() any {
		//exhaustive:ignore foo
		return map[t1]bool{x0: true}
	}
	_ = tmp3
}
