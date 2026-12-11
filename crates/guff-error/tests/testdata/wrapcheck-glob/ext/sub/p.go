package sub

import "errors"

func F() error { return errors.New("ext/sub") }
