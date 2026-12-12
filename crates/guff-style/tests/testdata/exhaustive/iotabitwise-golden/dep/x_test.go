package dep_test

import "test/dep"

// The external test package imports dep under test: unlike shapes, it sees
// the members declared in dep_test.go (D9, and all of G).
func xd(v dep.D) {
	switch v {
	case dep.D0, dep.D1:
	}
}

func xg(v dep.G) {
	switch v {
	case dep.G0:
	}
}
