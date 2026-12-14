// InsecureSkipVerify via const with NOT (resolves to true, high confidence)
package main

import "crypto/tls"

const skipVerify = !false

func main() {
	_ = &tls.Config{InsecureSkipVerify: skipVerify}
}
