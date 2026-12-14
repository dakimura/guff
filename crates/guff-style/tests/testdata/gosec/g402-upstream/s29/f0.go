// MinVersion set by assignment is safe (no issue)
package main

import "crypto/tls"

func main() {
	cfg := &tls.Config{}
	cfg.MinVersion = tls.VersionTLS12
	_ = cfg
}
