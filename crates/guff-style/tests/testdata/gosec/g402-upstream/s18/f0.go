// PreferServerCipherSuites with !true (resolves to false)
package main

import "crypto/tls"

func main() {
	_ = &tls.Config{PreferServerCipherSuites: !true}
}
