package time

type Duration int64

const (
	Nanosecond Duration = 1
	Second              = 1000000000 * Nanosecond
)
