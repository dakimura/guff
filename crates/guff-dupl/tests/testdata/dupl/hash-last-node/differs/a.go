package differs

func f1(xs []int) int {
	total := 0
	for i, v := range xs {
		if v > i {
			total += v
		} else {
			total -= i
		}
	}
	return total
}

func f2(xs []int) int {
	total := 0
	for i, v := range xs {
		if v > i {
			total += v
		} else {
			total -= i
		}
	}
	return total
}

func g1(xs []int) int {
	total := 0
	for i, v := range xs {
		if v > i {
			total += v
		} else {
			total -= i
		}
	}
	return 1
}

func g2(xs []int) int {
	total := 0
	for i, v := range xs {
		if v > i {
			total += v
		} else {
			total -= i
		}
	}
	return 1
}
