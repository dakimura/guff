// Package other holds the named types whose qualified names the messages print.
package other

type T struct{ N int }

type Slice []T

func Names() []string { return nil }
