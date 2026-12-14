// PreferServerCipherSuites unknown → low-confidence
package main

import "crypto/tls"

var prefer bool // unresolved

func main() {
	_ = &tls.Config{PreferServerCipherSuites: prefer}
}
