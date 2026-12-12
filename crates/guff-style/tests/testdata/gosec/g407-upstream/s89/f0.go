package main

import (
	"crypto/cipher"
)

func seal(aead cipher.AEAD, plaintext []byte) (ciphertext []byte, nonce []byte) {
	nonce = []byte("ILoveMyNonce")
	return aead.Seal(nil, nonce, plaintext, nil), nonce
}

func main() {}
