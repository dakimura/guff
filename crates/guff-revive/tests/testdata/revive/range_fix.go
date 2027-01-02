// Package rangefix holds loops whose first line revive would replace although
// more than the header is on it.
package rangefix

func f(s []int, use func(int)) {
	for i, _ := range (s) { // fixed
		use(i)
	}
	for i, _ := range s { use(i) }
	if len(s) > 0 { for i, _ := range s {
		use(i)
	}}
again:
	for i, _ := range s {
		use(i)
		continue again
	}
next: for i, _ := range s {
		use(i)
		continue next
	}
	for i, /* goes too */ _ := range s {
		use(i)
	}
	for i,
		_ := range s {
		use(i)
	}
	for i, _ := range [2]string{"// a", "b" +
		"c"} {
		use(i)
	}
}
