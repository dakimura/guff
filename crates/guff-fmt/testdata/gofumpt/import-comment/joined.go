package joined

import (
	"fmt"
	"os" // needed for args

	"corp/lib"
)

func F() { fmt.Println(os.Args, lib.X) }
