// MinVersion 0 is safe on Go 1.18+ (defaults to TLS 1.2)
package main
import (
	"crypto/tls"
	"fmt"
)

func CaseNotError() *tls.Config {
	var v = &tls.Config{
		MinVersion: 0,
	}
	return v
}

func main() {
    a := CaseNotError()
	fmt.Printf("Debug: %v\n", a.MinVersion)
}
