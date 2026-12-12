package main

import (
	"crypto/cipher"
	"crypto/rand"
)

func seal(aead cipher.AEAD, plaintext []byte) (ciphertext []byte, nonce [12]byte) {
	_, _ = rand.Read(nonce[:])
	return aead.Seal(nil, nonce[:], plaintext, nil), nonce
}

func main() {}
