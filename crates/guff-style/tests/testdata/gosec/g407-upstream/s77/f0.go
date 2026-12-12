package main

import (
	"crypto/cipher"
	"io"
)

func seal(r io.Reader, aead cipher.AEAD, plaintext []byte) []byte {
	nonce := make([]byte, 12)
	r.Read(nonce)
	return aead.Seal(nil, nonce, plaintext, nil)
}

func main() {}
