package b

import "example.com/dep/a"

func H() int { return a.F([]int{1}) }
