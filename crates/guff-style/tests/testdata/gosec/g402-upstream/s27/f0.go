// MinVersion too low set by assignment
package main

import "crypto/tls"

func main() {
	cfg := &tls.Config{}
	cfg.MinVersion = tls.VersionTLS10
	_ = cfg
}
