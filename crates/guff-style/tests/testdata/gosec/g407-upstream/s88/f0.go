package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"errors"
)

type keyring struct {
	key []byte
}

func (k *keyring) seal(plaintext []byte) (ciphertext []byte, nonce [12]byte, err error) {
	if k == nil {
		return nil, nonce, errors.New("no keyring")
	}
	block, err := aes.NewCipher(k.key)
	if err != nil {
		return nil, nonce, err
	}
	aead, err := cipher.NewGCM(block)
	if err != nil {
		return nil, nonce, err
	}
	if _, err := rand.Read(nonce[:]); err != nil {
		return nil, nonce, err
	}
	return aead.Seal(nil, nonce[:], plaintext, nil), nonce, nil
}

func main() {}
