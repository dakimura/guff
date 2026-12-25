package never

func inOther() {}

// doc
func inOther2() {}
func cond(b bool) {
	f := inOther
	if b {
		f = top
	}
	if f == nil {
	}
}
