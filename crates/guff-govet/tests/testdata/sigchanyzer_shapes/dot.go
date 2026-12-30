package sig2

import (
	"os"
	. "os/signal"
)

func f() {
	c := make(chan os.Signal)
	Notify(c)
	fn := Notify
	fn(c)
}
