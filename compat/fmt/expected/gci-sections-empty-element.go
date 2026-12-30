package fixture

import (
	"fmt"
	"os"

	"example.com/mine/pkg"
	"github.com/other/thing"
)

var _ = fmt.Sprint(os.Args, pkg.X, thing.Y)
