package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
)

func main() {
	nonce := make([]byte, 12)
	rand.Read(nonce)
	nonce[0] = 1
	block, _ := aes.NewCipher([]byte("12345678123456781234567812345678"))
	aesGCM, _ := cipher.NewGCM(block)
	_ = aesGCM.Seal(nil, nonce, []byte("My secret message"), nil)
}
