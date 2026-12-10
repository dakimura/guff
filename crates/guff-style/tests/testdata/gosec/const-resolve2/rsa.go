package p

import (
	"crypto/rand"
	"crypto/rsa"
	"math"
)

const (
	weakBits   = 1024
	strongBits = 4096
)

const typedBits int64 = 512

func keys(n int) {
	_, _ = rsa.GenerateKey(rand.Reader, 1024)           // literal
	_, _ = rsa.GenerateKey(rand.Reader, 2048)           // strong literal
	_, _ = rsa.GenerateKey(rand.Reader, weakBits)       // named constant
	_, _ = rsa.GenerateKey(rand.Reader, strongBits)     // strong named constant
	_, _ = rsa.GenerateKey(rand.Reader, 1<<10)          // constant expression
	_, _ = rsa.GenerateKey(rand.Reader, 1<<12)          // strong constant expression
	_, _ = rsa.GenerateKey(rand.Reader, (1024))         // parenthesized literal
	_, _ = rsa.GenerateKey(rand.Reader, int(typedBits)) // typed constant converted
	_, _ = rsa.GenerateKey(rand.Reader, math.MaxInt8)   // other-package constant
	_, _ = rsa.GenerateKey(rand.Reader, 1024.0)         // untyped float constant
	_, _ = rsa.GenerateKey(rand.Reader, weakBits*2)     // 2048
	_, _ = rsa.GenerateKey(rand.Reader, n)              // not a constant
	_, _ = rsa.GenerateKey(rand.Reader, -1)             // negative constant
	_, _ = rsa.GenerateKey(rand.Reader, 'a')            // rune constant

	bits := 1024
	_, _ = rsa.GenerateKey(rand.Reader, bits) // variable
}
