package p

// G402 shapes beyond gosec's own samples (gosec v2.30.0 rules/tls.go):
// how MinVersion / MaxVersion values resolve (resolveTLSVersion), how
// InsecureSkipVerify / PreferServerCipherSuites values resolve
// (resolveBoolConst), which finding wins when a literal has several, and
// where the version finding is reported (the literal, or the assignment).

import (
	"crypto/tls"
	t2 "crypto/tls"
)

const lowConst = tls.VersionTLS10
const lowLit = 0x0301
const okConst = tls.VersionTLS12
const yes = true
const notYes = !true
const notNo = !false

var pkgLow uint16 = 0x0302
var pkgUnset uint16

func versionsComposite(param uint16, f func() uint16) []*tls.Config {
	var local uint16 = tls.VersionTLS11
	var localLit uint16 = 769
	copied := pkgLow // := whose initializer is another identifier
	var declared uint16
	declared = tls.VersionTLS10
	var a, b uint16 = tls.VersionTLS10, tls.VersionTLS13
	c, d := pair()
	return []*tls.Config{
		{MinVersion: tls.VersionTLS10},          // elided type: not matched
		&tls.Config{MinVersion: tls.VersionTLS10}, // selector
		&tls.Config{MinVersion: tls.VersionTLS11},
		&tls.Config{MinVersion: tls.VersionTLS12},
		&tls.Config{MinVersion: tls.VersionTLS13},
		&tls.Config{MinVersion: tls.VersionSSL30}, // not in the map: 0
		&tls.Config{MinVersion: t2.VersionTLS10},  // renamed import
		&tls.Config{MinVersion: 0x0301},           // literal
		&tls.Config{MinVersion: 0x0303},
		&tls.Config{MinVersion: 769},
		&tls.Config{MinVersion: 0},
		&tls.Config{MinVersion: 1},
		&tls.Config{MinVersion: 0b1100000001},
		&tls.Config{MinVersion: 0x03_01},
		&tls.Config{MinVersion: (tls.VersionTLS10)}, // parenthesised: unresolved
		&tls.Config{MinVersion: uint16(0x0301)},     // conversion: unresolved
		&tls.Config{MinVersion: lowConst},           // const -> selector
		&tls.Config{MinVersion: lowLit},             // const -> literal
		&tls.Config{MinVersion: okConst},
		&tls.Config{MinVersion: crossFileLow}, // declared in the other file
		&tls.Config{MinVersion: pkgLow},
		&tls.Config{MinVersion: pkgUnset},
		&tls.Config{MinVersion: local},
		&tls.Config{MinVersion: localLit},
		&tls.Config{MinVersion: copied},
		&tls.Config{MinVersion: declared}, // no initializer
		&tls.Config{MinVersion: a},
		&tls.Config{MinVersion: b},
		&tls.Config{MinVersion: c}, // `c, d := pair()`: c's initializer is the call
		&tls.Config{MinVersion: d},
		&tls.Config{MinVersion: param},
		&tls.Config{MinVersion: f()},
		&tls.Config{MaxVersion: tls.VersionTLS12},
		&tls.Config{MaxVersion: tls.VersionTLS13},
		&tls.Config{MaxVersion: 0},
		&tls.Config{MaxVersion: lowConst},
		&tls.Config{MaxVersion: 0x0303},
		&tls.Config{MaxVersion: param},
		&tls.Config{MinVersion: 0, MaxVersion: tls.VersionTLS10},   // min 0 returns first
		&tls.Config{MinVersion: param, MaxVersion: tls.VersionTLS10}, // unresolved min is 0 too
		&tls.Config{MinVersion: tls.VersionTLS13, MaxVersion: tls.VersionTLS10},
		&tls.Config{MinVersion: tls.VersionTLS10, MaxVersion: tls.VersionTLS10}, // min wins
		&tls.Config{InsecureSkipVerify: true, MinVersion: tls.VersionTLS10},     // first issue wins
		&tls.Config{MinVersion: tls.VersionTLS10, InsecureSkipVerify: true},
		&tls.Config{MinVersion: tls.VersionTLS10, CipherSuites: []uint16{tls.TLS_RSA_WITH_RC4_128_SHA}},
		&tls.Config{MinVersion: tls.VersionTLS10, InsecureSkipVerify: false},
		&t2.Config{MinVersion: t2.VersionTLS11},
	}
}

func pair() (uint16, uint16) { return tls.VersionTLS10, tls.VersionTLS10 }

func boolsComposite(param bool) []*tls.Config {
	local := true
	localNot := !true
	var declared bool
	declared = true
	return []*tls.Config{
		&tls.Config{InsecureSkipVerify: true},
		&tls.Config{InsecureSkipVerify: false},
		&tls.Config{InsecureSkipVerify: !false},
		&tls.Config{InsecureSkipVerify: !true},
		&tls.Config{InsecureSkipVerify: !!true},  // two NOTs: unknown
		&tls.Config{InsecureSkipVerify: !!false}, // two NOTs: unknown
		&tls.Config{InsecureSkipVerify: (true)},  // parenthesised: unknown
		&tls.Config{InsecureSkipVerify: !(true)},
		&tls.Config{InsecureSkipVerify: yes},
		&tls.Config{InsecureSkipVerify: notYes},
		&tls.Config{InsecureSkipVerify: notNo},
		&tls.Config{InsecureSkipVerify: local},
		&tls.Config{InsecureSkipVerify: localNot},
		&tls.Config{InsecureSkipVerify: declared},
		&tls.Config{InsecureSkipVerify: crossFileYes},
		&tls.Config{InsecureSkipVerify: param},
		&tls.Config{InsecureSkipVerify: 1 == 1},
		&tls.Config{PreferServerCipherSuites: false},
		&tls.Config{PreferServerCipherSuites: true},
		&tls.Config{PreferServerCipherSuites: !true},
		&tls.Config{PreferServerCipherSuites: !false},
		&tls.Config{PreferServerCipherSuites: !!true},
		&tls.Config{PreferServerCipherSuites: yes},
		&tls.Config{PreferServerCipherSuites: notYes},
		&tls.Config{PreferServerCipherSuites: localNot},
		&tls.Config{PreferServerCipherSuites: param},
		&tls.Config{PreferServerCipherSuites: false, InsecureSkipVerify: true},
		&tls.Config{InsecureSkipVerify: true, PreferServerCipherSuites: false},
	}
}

func assignments(cfg *tls.Config, param uint16, ok bool) tls.Config {
	var conf tls.Config
	conf.MinVersion = tls.VersionTLS10
	conf.MinVersion = tls.VersionTLS12
	conf.MinVersion = 0
	conf.MinVersion = lowLit
	conf.MinVersion = param
	conf.MaxVersion = tls.VersionTLS11
	conf.MaxVersion = 0
	conf.MaxVersion = tls.VersionTLS13
	cfg.MinVersion = tls.VersionTLS11
	cfg.MaxVersion = 0x0302
	cfg.MinVersion, cfg.MaxVersion = tls.VersionTLS13, tls.VersionTLS10 // only Lhs[0]
	cfg.MaxVersion, cfg.MinVersion = tls.VersionTLS13, tls.VersionTLS10
	cfg.PreferServerCipherSuites = false
	cfg.PreferServerCipherSuites = ok
	cfg.PreferServerCipherSuites = true
	cfg.InsecureSkipVerify = ok
	cfg.InsecureSkipVerify = !!true
	cfg.CipherSuites = []uint16{tls.TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256, tls.TLS_RSA_WITH_AES_128_CBC_SHA}
	pp := &cfg
	(*pp).MinVersion = tls.VersionTLS10 // through a deref
	conf.MinVersion += 1
	return conf
}
