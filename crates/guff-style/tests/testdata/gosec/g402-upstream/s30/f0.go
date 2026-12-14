// MinVersion assigned on one config is not applied to the next tls.Config literal
package main

import "crypto/tls"

func legacy() tls.Config {
	var cfg tls.Config
	cfg.MinVersion = tls.VersionTLS10 // #nosec G402 -- legacy device
	return cfg
}

func modern() *tls.Config {
	return &tls.Config{ServerName: "example.com"}
}

func main() {
	_ = legacy()
	_ = modern()
}
