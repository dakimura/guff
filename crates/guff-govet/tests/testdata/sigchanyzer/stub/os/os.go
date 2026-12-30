package os

type Signal interface {
	String() string
	Signal()
}

var Interrupt Signal
