package dbg

import (
	"crypto/aes"
	"crypto/cipher"
	"net/http"
	"os"
)

func lenGuard(ok bool) byte {
	s := make([]byte, 2)
	if len(s) > 5 {
		if ok {
			_ = s
		}
		return s[4]
	}
	return s[3]
}

func addrOfElem() byte {
	s := make([]byte, 2)
	_ = s
	p := &s[1]
	_ = p
	_ = s[:1]
	return s[4]
}

func loopIndex() int {
	s := make([]int, 4)
	t := 0
	for i := 0; i < 8; i++ {
		_ = i
		_ = s
		t += s[i]
	}
	return t
}

func appended() int {
	a := append([]int{}, 1, 2)
	_ = a
	if len(a) > 3 {
		_ = a
	}
	return a[5]
}

func nilSlice(ok bool) int {
	var a []int
	_ = a
	if len(a) == 2 {
		if ok {
			_ = a
		}
		return a[1]
	}
	return a[0]
}

func arrayCopy() int {
	var a [4]int
	b := a[1:3]
	_ = b
	_ = a
	return b[3]
}

func nonce(key, data []byte, ok bool) []byte {
	block, _ := aes.NewCipher(key)
	gcm, _ := cipher.NewGCM(block)
	n := []byte("123456789012")
	_ = n
	if ok {
		_ = n
		n = make([]byte, 12)
		_ = n
	}
	return gcm.Seal(nil, n, data, nil)
}

func nonceParam(gcm cipher.AEAD, n, data []byte) []byte {
	_ = n
	return gcm.Seal(nil, n, data, nil)
}

func callsNonceParam(gcm cipher.AEAD, data []byte) []byte {
	n := make([]byte, 12)
	_ = n
	return nonceParam(gcm, n, data)
}

func handler(w http.ResponseWriter, r *http.Request) {
	name := r.URL.Query().Get("name")
	_ = name
	if name == "" {
		_ = r
		name = "x"
	}
	_ = name
	f, err := os.Open(name)
	_ = f
	_ = err
	q := r
	_ = q
	_, _ = w.Write([]byte(q.FormValue("a")))
}

func redirect(req *http.Request, via []*http.Request) error {
	_ = via
	h := req.Header
	_ = h
	h.Set("Authorization", via[0].Header.Get("Authorization"))
	return nil
}
