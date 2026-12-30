package suitehelper

import (
	"testing"

	"github.com/stretchr/testify/suite"
)

type S struct{ suite.Suite }

func TestS(t *testing.T) { suite.Run(t, new(S)) }

func (s *S) one() {
	s.T().Helper()
	s.True(true)
}

func (s *S) two() {
	s.T().
		Helper()
	s.True(true)
}

func (s *S) three() {
	s.T().Helper( /* c */ )
	s.True(true)
}

func (s *S) four() {
	(s.T()).Helper()
	s.True(true)
}
