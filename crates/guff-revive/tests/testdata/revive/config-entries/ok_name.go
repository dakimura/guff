package entries

import "os"

func two(a, _ int) int {
	return a + len(os.Args)
}
