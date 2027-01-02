package branches

var b = func() {
	break
}

func g() {
	var s string = 1
	{
		goto N
	}
	s, t := "", func() { continue }
N:
}
