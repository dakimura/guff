package aliases

type box[T any] struct{ v T }

func (b *box[T]) get() T { return b.v }
func (b *box[T]) deadGet() T { return b.v }

type intBox = box[int]

func Live() { new(intBox).get() }

type deadIntBox = box[int]

func dead() { new(deadIntBox).deadGet() }

type plain struct{}
type plainAlias = plain

func (p *plainAlias) Exported() {}
func (p *plainAlias) private() {}
func (p plain) Direct() {}

func Plain() { _ = plain{} }

type defd box[string]

func (d defd) m() string { return d.v }

func Defd() { defd{}.m() }
func deadDefd() { _ = defd{}.v }
