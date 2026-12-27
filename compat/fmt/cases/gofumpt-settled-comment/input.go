package a

import (
	"errors"

	fspkg /* c */ "io/fs"
	"os" // c

)

var (
	_ = errors.New
	_ = fspkg.ErrExist
	_ = os.Args
)
