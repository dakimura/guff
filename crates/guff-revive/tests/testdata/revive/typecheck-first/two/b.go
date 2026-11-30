package two

import "time"

// B is excluded from time-equal.
func B(t1, t2 time.Time) bool { return t1 == t2 }
