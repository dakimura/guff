// InsecureSkipVerify false set through a *tls.Config (no issue)
package main

import "crypto/tls"

func main() {
	cfg := &tls.Config{}
	cfg.InsecureSkipVerify = false
	_ = cfg
}
