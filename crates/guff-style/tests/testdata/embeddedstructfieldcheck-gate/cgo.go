package p

/*
static int one(void) { return 1; }
*/
import "C"

type CgoHolder struct {
	Base
	N C.int
}

func cone() int { return int(C.one()) }
