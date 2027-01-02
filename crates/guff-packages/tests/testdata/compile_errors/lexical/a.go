package a

// int x;
import "C"

func F() int { return int(C.x) }
