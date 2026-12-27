package a

import (
	"errors"

	fspkg "io/fs" /* c */
	"os"          // c
)

var (
	_ = errors.New
	_ = fspkg.ErrExist
	_ = os.Args
)
