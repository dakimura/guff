package noreturn

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"net/http"
	"os"
	"os/exec"
)

// G602: a length check whose body does not return.

func g602Fail(n int) int {
	s := make([]int, 2)
	if len(s) < 5 {
		fail()
	}
	return s[4]
}

func g602Exit(n int) int {
	s := make([]int, 2)
	if len(s) < 5 {
		os.Exit(1)
	}
	return s[4]
}

func g602After() int {
	s := make([]int, 2)
	fail()
	return s[4]
}

func g602AfterExit() int {
	s := make([]int, 2)
	os.Exit(1)
	return s[4]
}

func g602Param(s []int) int {
	if len(s) < 5 {
		fail()
	}
	t := s[:3]
	return t[4]
}

// G118: a cancel that is not called, and loops without an exit.

func g118Fail(ctx context.Context) {
	ctx, cancel := context.WithCancel(ctx)
	fail()
	cancel()
	<-ctx.Done()
}

func g118Exit(ctx context.Context) {
	ctx, cancel := context.WithCancel(ctx)
	os.Exit(1)
	cancel()
	<-ctx.Done()
}

func g118Dead(ctx context.Context) {
	fail()
	ctx, _ = context.WithCancel(ctx)
	<-ctx.Done()
}

func g118Loop(ctx context.Context) {
	for {
		if _, err := http.Get("http://example.com"); err != nil {
			fail()
		}
	}
}

func g118LoopExit(ctx context.Context) {
	for {
		if _, err := http.Get("http://example.com"); err != nil {
			os.Exit(1)
		}
	}
}

func g118LoopFail(ctx context.Context) {
	for {
		_, _ = http.Get("http://example.com")
		fail()
	}
}

func g118Go(ctx context.Context) {
	go func() {
		_ = context.Background()
		fail()
	}()
	fail()
	go func() {
		_ = context.Background()
	}()
}

// G407: a fixed nonce behind a call that does not return.

func g407Fail(b cipher.Block, data []byte) []byte {
	aead, _ := cipher.NewGCM(b)
	fail()
	return aead.Seal(nil, []byte("123456789012"), data, nil)
}

func g407Exit(data []byte) []byte {
	b, err := aes.NewCipher(data)
	if err != nil {
		fail()
	}
	aead, _ := cipher.NewGCM(b)
	os.Exit(1)
	return aead.Seal(nil, []byte("123456789012"), data, nil)
}

// The taint rules.

func taintFail(w http.ResponseWriter, r *http.Request) {
	q := r.FormValue("q")
	fail()
	_ = exec.Command(q).Run()
	_, _ = os.Open(q)
	_, _ = w.Write([]byte(q))
}

func taintExit(w http.ResponseWriter, r *http.Request) {
	q := r.FormValue("q")
	os.Exit(1)
	_ = exec.Command(q).Run()
	_, _ = os.Open(q)
	_, _ = w.Write([]byte(q))
}

func taintGuard(w http.ResponseWriter, r *http.Request) {
	q := r.FormValue("q")
	if q == "" {
		fail()
	}
	_ = exec.Command(q).Run()
}

func taintPhi(w http.ResponseWriter, r *http.Request, ok bool) {
	q := "ls"
	if !ok {
		q = r.FormValue("q")
		fail()
	}
	_ = exec.Command(q).Run()
}

func taintPhiMaybe(w http.ResponseWriter, r *http.Request, ok bool) {
	q := "ls"
	if !ok {
		q = r.FormValue("q")
		maybe(1)
	}
	_ = exec.Command(q).Run()
}
