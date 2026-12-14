// MaxVersion explicitly low via variable
package main

import "crypto/tls"

func main() {
	var lowMax uint16 = tls.VersionTLS10
	_ = &tls.Config{MaxVersion: lowMax}
}
