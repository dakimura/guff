package p

import "sync"

type Guarded struct {
	sync.Mutex

	X int
}

type GuardedPtr struct {
	*sync.RWMutex
}

type OnlyEmbedded struct {
	Base
	*Plain
}

type Ordered struct {
	Base

	// Y is documented and separated, so nothing is reported.
	Y int
}
