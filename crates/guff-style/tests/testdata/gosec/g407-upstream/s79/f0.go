package main

import (
	"crypto/aes"
	"crypto/cipher"
)

func main() {
	iv := new([16]byte)
	block, _ := aes.NewCipher([]byte("12345678123456781234567812345678"))
	_ = cipher.NewCTR(block, iv[:])
}
