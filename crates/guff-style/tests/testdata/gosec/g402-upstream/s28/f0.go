// MaxVersion too low set by assignment
package main

import "crypto/tls"

func main() {
	var cfg tls.Config
	cfg.MaxVersion = tls.VersionTLS11
	_ = cfg
}
