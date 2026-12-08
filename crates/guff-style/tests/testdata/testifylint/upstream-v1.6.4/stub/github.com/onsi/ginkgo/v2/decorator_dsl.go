package ginkgo

import (
	"github.com/onsi/ginkgo/v2/internal"
)

type Offset = internal.Offset
type FlakeAttempts = internal.FlakeAttempts
type MustPassRepeatedly = internal.MustPassRepeatedly

const Focus = internal.Focus
const Pending = internal.Pending
const Serial = internal.Serial
const Ordered = internal.Ordered
const ContinueOnFailure = internal.ContinueOnFailure
const OncePerOrdered = internal.OncePerOrdered

func Label(labels ...string) Labels {
	panic("stub")
}

type Labels = internal.Labels
type PollProgressAfter = internal.PollProgressAfter
type PollProgressInterval = internal.PollProgressInterval
type NodeTimeout = internal.NodeTimeout
type SpecTimeout = internal.SpecTimeout
type GracePeriod = internal.GracePeriod

const SuppressProgressReporting = internal.SuppressProgressReporting
