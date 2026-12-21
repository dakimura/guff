package p_test

func joinA(m map[string]string, keys []string) []string {
	out := make([]string, 0, len(keys))
	for _, k := range keys {
		v, ok := m[k]
		if !ok {
			continue
		}
		if len(v) > 10 {
			v = v[:10]
		}
		out = append(out, k+"="+v)
	}
	return out
}

func joinB(m map[string]string, keys []string) []string {
	out := make([]string, 0, len(keys))
	for _, k := range keys {
		v, ok := m[k]
		if !ok {
			continue
		}
		if len(v) > 10 {
			v = v[:10]
		}
		out = append(out, k+"="+v)
	}
	return out
}
