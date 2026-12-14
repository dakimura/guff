// MaxVersion 0 without MinVersion is safe (use latest)
package main

import "crypto/tls"

func main() {
	_ = &tls.Config{
		MaxVersion: 0,
		ServerName: "example.com",
	}
}
