package entries

import "os"

func three(a, b, c int) (int, int, int, int) {
	return a, a, a, len(os.Args)
}
