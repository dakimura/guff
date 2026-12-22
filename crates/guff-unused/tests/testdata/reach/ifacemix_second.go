package ifacemix

type genIn struct{}

func (genIn) generated() int { return 0 }

type genBad struct{}

func (genBad) generated() string { return "" }

func Second() any { return genBad{} }
