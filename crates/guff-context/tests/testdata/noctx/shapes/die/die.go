// Package die holds a helper that cannot return: ctrlflow exports a NoReturn
// fact for Die, and buildssa drops what follows a call to it elsewhere.
package die

import "os"

func Die() { os.Exit(1) }
