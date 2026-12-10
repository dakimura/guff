package p

import (
	"io/fs"
	"os"
)

const weakPerm = 0o777
const safePerm = 0o600
const weakDir = 0o777
const safeDir = 0o750

type myMode os.FileMode

const typedWeak myMode = 0o666

func perms(v os.FileMode, n int) {
	// G302: os.OpenFile / os.Chmod.
	_ = os.Chmod("/tmp/a", weakPerm)                                 // named constant: reported
	_ = os.Chmod("/tmp/a", safePerm)                                 // named constant, safe
	_ = os.Chmod("/tmp/a", 0o600|0o066)                              // constant expression: reported
	_ = os.Chmod("/tmp/a", os.FileMode(0o777))                       // conversion: reported
	_ = os.Chmod("/tmp/a", os.FileMode(safePerm))                    // conversion, safe
	_ = os.Chmod("/tmp/a", (0o777))                                  // parenthesized: reported
	_ = os.Chmod("/tmp/a", fs.ModePerm)                              // other-package constant: reported
	_ = os.Chmod("/tmp/a", os.ModePerm)                              // isOsPerm: reported
	_ = os.Chmod("/tmp/a", v)                                        // variable: silent
	_ = os.Chmod("/tmp/a", os.FileMode(n))                           // non-constant conversion: silent
	_ = os.Chmod("/tmp/a", os.FileMode(typedWeak))                   // typed constant: reported
	_ = os.Chmod("/tmp/a", 0o700&^0o077)                             // and-not, safe
	_ = os.Chmod("/tmp/a", 1<<9-1)                                   // shift: reported
	_ = os.Chmod("/tmp/a", fs.ModeDir|0o600)                         // high bit: reported
	f, _ := os.OpenFile("/tmp/b", os.O_CREATE|os.O_WRONLY, weakPerm) // reported
	_ = f
	g, _ := os.OpenFile("/tmp/b", os.O_CREATE|os.O_WRONLY, safePerm|0o004) // reported
	_ = g

	// G301: os.Mkdir / os.MkdirAll.
	_ = os.Mkdir("/tmp/d", weakDir)                 // reported
	_ = os.Mkdir("/tmp/d", safeDir)                 // safe
	_ = os.MkdirAll("/tmp/d", os.FileMode(weakDir)) // reported
	_ = os.MkdirAll("/tmp/d", 0o700|0o050)          // safe
	_ = os.MkdirAll("/tmp/d", 0o700|0o055)          // reported

	// G306: os.WriteFile.
	_ = os.WriteFile("/tmp/w", nil, weakPerm)                     // reported
	_ = os.WriteFile("/tmp/w", nil, safePerm)                     // safe
	_ = os.WriteFile("/tmp/w", nil, os.FileMode(0o644))           // reported
	_ = os.WriteFile("/tmp/w", nil, (safePerm))                   // safe
	_ = os.WriteFile("/tmp/w", nil, 0o200+0o400+0o004)            // reported
	_ = os.WriteFile("/tmp/w", nil, fs.FileMode(typedWeak)&0o600) // safe
}
