// Package order puts two gosec findings on one line, so that `uniq-by-line`
// keeps the one gosec reports first.
package order

import (
	"crypto/md5"
	"crypto/tls"
	"database/sql"
	"fmt"
	"io/fs"
	"math/rand"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
)

// A statement comes before the call it consists of.
func statements(p string, b []byte) {
	exec.Command("sh", p).Run()
	os.Open(p)
	os.MkdirAll(p, 0777)
	os.WriteFile(p, b, 0666)
	os.Chmod(p, 0777)
	http.Get(p)
}

// On two lines both are left.
func split(p string) {
	exec.
		Command("sh", p).
		Run()
	os.MkdirAll(
		name(os.ReadFile(p)),
		0777)
}

func name(b []byte, _ error) string { return string(b) }

func sum(b []byte, _ error) [16]byte { return md5.Sum(b) }

// An enclosing call comes before the calls in its arguments, and siblings
// come from left to right.
func nested(p string, b []byte) {
	_ = os.WriteFile(name(os.ReadFile(p)), b, 0666)
	_ = exec.Command("sh", name(os.ReadFile(p)))
	_, _ = os.ReadFile(name(exec.Command("sh", p).Output()))
	_, _ = rand.Int(), os.MkdirAll(p, 0777)
	_, _ = os.MkdirAll(p, 0777), rand.Int()
	_ = md5.Sum([]byte(fmt.Sprint(rand.Int())))
}

// An assignment comes before its right-hand side.
func assigned(p string) {
	password := name(os.ReadFile(p)) + "f62e5bcda4fae4f82370da0c6f20697b8f8447ef"
	token, _ := "f62e5bcda4fae4f82370da0c6f20697b8f8447ef", os.MkdirAll(p, 0777)
	_, _ = password, token
}

// G402 is reported at the field's value, but found at the literal.
func tlsConfigs(p string) {
	_ = &tls.Config{ServerName: name(os.ReadFile(p)), InsecureSkipVerify: true}
	_ = &tls.Config{ServerName: name(os.ReadFile(p)), MinVersion: tls.VersionTLS10}
	_ = &http.Transport{TLSClientConfig: &tls.Config{ServerName: name(os.ReadFile(p)), InsecureSkipVerify: true}}
	_ = &http.Server{Addr: name(os.ReadFile(p)), TLSConfig: &tls.Config{InsecureSkipVerify: true}}
	f(rand.Int(), &tls.Config{InsecureSkipVerify: true})
	f(0, &tls.Config{InsecureSkipVerify: true, Time: nil}, rand.Int())
}

func f(...any) {}

// G201 and G202 are reported at the query, but found at the statement that
// runs it, which is after everything on the query's own line.
func queries(db *sql.DB, p string) {
	q := fmt.Sprintf("SELECT * FROM t WHERE a = %s AND b = %d", p, rand.Int())
	_, _ = db.Query(q)
	c := "SELECT * FROM t WHERE a = " + p + name(os.ReadFile(p))
	_, _ = db.Query(c)
	_, _ = db.Query("SELECT * FROM t WHERE a = " + name(os.ReadFile(p)))
	_, _ = db.Query("SELECT * FROM t WHERE a = "+p, rand.Int())
}

// Only the first SQL call of an assignment is looked at.
func twoQueries(db *sql.DB, p string) {
	a, b := db.QueryRow("SELECT * FROM t WHERE a = "+p),
		db.QueryRow("SELECT * FROM t WHERE b = "+p)
	c, d := db.QueryRow("SELECT 1"),
		db.QueryRow("SELECT * FROM t WHERE d = "+p)
	e, g := name(nil, nil),
		db.QueryRow("SELECT * FROM t WHERE g = "+p)
	_, _, _, _, _, _ = a, b, c, d, e, g
}

// Analyzers run after every rule, wherever they report.
func analyzers(p string, b []byte, n int, r *http.Request) {
	_ = os.WriteFile(p, []byte{byte(n)}, 0666)
	_, _ = byte(n), os.MkdirAll(p, 0777)
	_, _ = os.Open(r.URL.Query().Get("f"))
	_ = exec.Command("sh", "-c", r.URL.Query().Get("f"))
	_, _ = &http.Cookie{Name: "a"}, rand.Int()
	_ = filepath.WalkDir(p, func(path string, _ fs.DirEntry, _ error) error {
		g, _ := os.Open(path)
		_ = g
		os.Remove(path)
		return nil
	})
	_, _ = b[:4:4][n&1], rand.Int()
}
