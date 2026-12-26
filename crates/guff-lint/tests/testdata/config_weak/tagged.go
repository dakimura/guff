//go:build weak && types

package weak

import "os"

func tagged() { os.Remove("tagged") }
