package brokendecl

// twin has a second implementation, but another excluded file of the
// directory does not parse, so upstream counts nothing and reports twin.
func twin(a, b int) int { return a + 1 }

func Use() int { return twin(1, 2) + twin(3, 4) }
