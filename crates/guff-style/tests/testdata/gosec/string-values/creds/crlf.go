package creds

func crlf() {
	passwordRaw := `aaa
aaa
aaa`
	passwordMix := `Hv7
kQ2`
	url := `see https://user:pass@example.com
now`
	key := `AKIA
I44QH8DHBEXAMPLE`
	_, _, _, _ = passwordRaw, passwordMix, url, key
}
