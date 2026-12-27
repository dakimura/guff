package a

import (
	"errors"
	. "io/fs" // c

	"os"
)

var (
	_ = errors.New
	_ = ErrExist
	_ = os.Args
)
