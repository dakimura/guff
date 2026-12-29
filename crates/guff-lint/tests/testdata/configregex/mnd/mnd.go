// Package mnd has magic numbers.
package mnd

import (
	"math"
	"net/http"
	"strconv"
	"time"
)

type mystrconv struct{}

func (mystrconv) FormatInts(...int) {}

func use(...any) {}

func useé(int)  {}
func usex(int)  {}
func usexx(int) {}
func plain(int) {}

func calls() {
	use(math.Pow(3, 4))
	use(http.StatusText(200))
	use(time.Date(2026, 12, 29, 10, 11, 12, 13, time.UTC))
	use(time.Unix(14, 15))
	use(strconv.FormatInt(16, 17))
	var mystrconv mystrconv
	mystrconv.FormatInts(18)
	useé(19)
	usex(20)
	usexx(21)
	func(int) {}(22)
	calls2(23)
}

func calls2(n int) int {
	if n > 24 {
		return 25
	}
	return n
}
