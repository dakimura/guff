package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
)

func randomIV() [16]byte {
	var iv [16]byte
	rand.Read(iv[:])
	return iv
}

func main() {
	iv := randomIV()
	block, _ := aes.NewCipher([]byte("12345678123456781234567812345678"))
	_ = cipher.NewCTR(block, iv[:])
}
