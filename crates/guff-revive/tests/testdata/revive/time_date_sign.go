// Package tdsign holds signed time.Date arguments.
package tdsign

import "time"

// Dates passes signed literals, signs over parentheses, and a year below zero.
func Dates() []time.Time {
	return []time.Time{
		time.Date(2020, -1, 1, 0, 0, 0, 0, time.UTC),
		time.Date(2020, 1, 1, 0, 0, 0, +1, time.UTC),
		time.Date(2020, 1, +
			1, 0, 0, 0, 0, time.UTC),
		time.Date(-44, 3, 15, 0, 0, 0, 0, time.UTC),
		// A sign over a parenthesised literal is not a signed literal.
		time.Date(2020, -(1), +(1), 0, 0, 0, 0, time.UTC),
		time.Date(2020, 1, 1, -0x1, 0, 0, 0, time.UTC),
	}
}
