package time

type Duration int64

type Time struct{ wall uint64 }

func (t Time) Add(d Duration) Time { return t }
func (t Time) Equal(u Time) bool   { return true }
