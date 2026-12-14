package p

import "crypto/tls"

// Declared in a second file: gosec's findDefinition walks the file that
// holds the object (ContainingFile), not the one being checked.

const crossFileLow = tls.VersionTLS11

var crossFileYes = true
