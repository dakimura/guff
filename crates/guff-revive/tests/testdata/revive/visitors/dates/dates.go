// Package dates holds time.Date calls.
package dates

import (
	"time"
	t2 "time"
)

func dates(d int, m time.Month) {
	_ = time.Date(2023, 1, 2, 3, 4, 5, 0, time.UTC)
	_ = time.Date(2023, 13, 2, 3, 4, 5, 0, time.UTC)
	_ = time.Date(2023, 2, 30, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, 2, 29, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2024, 2, 29, 0, 0, 0, 0, time.UTC)
	_ = time.Date(1900, 2, 29, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, time.April, 31, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, time.June, 32, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, 31, 12, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, 14, 40, 0, 0, 0, 0, time.UTC)
	_ = time.Date(31, 12, 2023, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, m, 31, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, m, 32, 0, 0, 0, 0, time.UTC)
	_ = time.Date(d, 2, 30, 0, 0, 0, 0, time.UTC)
	_ = time.Date(2023, 01, 02, 03, 04, 05, 06, time.UTC)
	_ = time.Date(2023, 0x1, 0b10, 0o7, 1_0, 1e1, 0x1p2, time.UTC)
	_ = time.Date(2023, 1.0, 2.0, 24, 60, 60, 1000000000, time.UTC)
	_ = time.Date(2023, -1, -2, -3, -4, -5, -6, time.UTC)
	_ = time.Date(2023, 0, 0, 0, 0, 0, 0, nil)
	_ = time.Date(2023, +1, (2), 0, 0, 0, 0, time.UTC)
	_ = t2.Date(2023, 2, 30, 0, 0, 0, 0, time.UTC)
}
