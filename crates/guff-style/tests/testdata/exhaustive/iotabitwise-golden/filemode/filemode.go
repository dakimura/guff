// Based on code from the standard Go library (exhaustive v0.18.0's
// enum/iotavalue/filemode.go testdata). See LICENSE file for details.

package filemode

type FileMode uint32

const (
	ModeDir        FileMode = 1 << (32 - 1 - iota)
	ModeAppend
	ModeExclusive
	ModeTemporary
	ModeSymlink
	ModeDevice
	ModeNamedPipe
	ModeSocket
	ModeSetuid
	ModeSetgid
	ModeCharDevice
	ModeSticky
	ModeIrregular

	ModeType = ModeDir | ModeSymlink | ModeNamedPipe | ModeSocket | ModeDevice | ModeCharDevice | ModeIrregular

	ModePerm FileMode = 0777
)

func f(m FileMode) {
	switch m {
	case ModeDir:
	}
}
