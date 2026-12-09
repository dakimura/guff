package testpkg

import "sync"

// rwMutex gives lock_unlock.go's S.mu the RWLock/RWUnlock methods its
// mutexOnStruct calls (upstream's file does not type-check: sync.Mutex has
// neither).
type rwMutex struct{ sync.Mutex }

func (m *rwMutex) RWLock()   { m.Lock() }
func (m *rwMutex) RWUnlock() { m.Unlock() }
