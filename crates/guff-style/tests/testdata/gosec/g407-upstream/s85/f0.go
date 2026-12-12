package main

import (
	"crypto/cipher"
	"io"
)

func stream(r io.Reader, block cipher.Block) cipher.Stream {
	var iv [16]byte
	r.Read(iv[:])
	return cipher.NewCTR(block, iv[:])
}

func main() {}
