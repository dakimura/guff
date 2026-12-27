package g602_unfold

type node struct{ kids []*node }

// The shape of opa's internal/edittree: eight self calls that all pass
// path[1:]. gosec v2.30.0 does not finish on it, so it is not a golden case.
func (n *node) unfold(path []int) int {
	switch path[0] {
	case 0:
		return n.kids[0].unfold(path[1:])
	case 1:
		return n.kids[1].unfold(path[1:])
	case 2:
		return n.kids[2].unfold(path[1:])
	case 3:
		return n.kids[3].unfold(path[1:])
	case 4:
		return n.kids[4].unfold(path[1:])
	case 5:
		return n.kids[5].unfold(path[1:])
	case 6:
		return n.kids[6].unfold(path[1:])
	default:
		return n.kids[7].unfold(path[1:])
	}
}

func use(n *node) int {
	return n.unfold([]int{1, 2, 3, 4})
}
