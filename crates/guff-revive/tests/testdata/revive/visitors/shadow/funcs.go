package shadow

import "sort"

func later() { sort.Ints(nil) }

type sorted struct{}

func (sorted) sort(sort int) (n int) { return n }
