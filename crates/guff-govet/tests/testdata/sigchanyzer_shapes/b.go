package sig

import (
	"os"
	"os/signal"
)

var otherFile = make(chan os.Signal)

var otherFn = signal.Notify
