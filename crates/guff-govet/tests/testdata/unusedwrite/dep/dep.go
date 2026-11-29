// Package dep is referenced from xp: members and types of another package
// print qualified by import path.
package dep

type Idx int

var V int

func F() int { return 0 }

func Gen[T any]() int { return 0 }

type T struct{}

func (T) M() int { return 0 }
