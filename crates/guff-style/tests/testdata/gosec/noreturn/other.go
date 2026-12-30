package noreturn

func failElsewhere() { failLast() }

func failLast() { panic("elsewhere") }
