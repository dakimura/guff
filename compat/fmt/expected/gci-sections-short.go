package fixture

import (
	"fmt"
	"github.com/other/thing"
	"os"

	"example.com/mine/pkg"
)

var _ = fmt.Sprint(os.Args, pkg.X, thing.Y)
