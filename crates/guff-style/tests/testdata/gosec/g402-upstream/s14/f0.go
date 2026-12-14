// InsecureSkipVerify with unary NOT (direct !false → true, high confidence)
package main

import "crypto/tls"

func main() {
	_ = &tls.Config{InsecureSkipVerify: !false}
}
