// PreferServerCipherSuites false (direct, medium severity)
package main

import "crypto/tls"

func main() {
	_ = &tls.Config{PreferServerCipherSuites: false}
}
