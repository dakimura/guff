package imports

import (
	"bytes"
	"crypto"
	_ "crypto/md5"
	. "crypto/rand"
	named "crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"go/ast"
	"go/build/constraint"
	`hash/crc32`
	"hash/fnv"
	"io/fs"
	"math/bits"
	"net/http/httptest"
	"net/http/httptrace"
	"os"
	"os/exec"
	"os/signal"
	"text/template/parse"
	"unicode/utf8"
)

var (
	_ bytes.Buffer
	_ crypto.Hash
	_ = Reader
	_ = named.New
	_ = hex.EncodeToString
	_ json.Decoder
	_ ast.Node
	_ constraint.Expr
	_ = crc32.NewIEEE
	_ = fnv.New32
	_ fs.FS
	_ = bits.Len
	_ httptest.Server
	_ httptrace.ClientTrace
	_ os.File
	_ exec.Cmd
	_ = signal.Notify
	_ parse.Node
	_ = utf8.RuneLen
)
