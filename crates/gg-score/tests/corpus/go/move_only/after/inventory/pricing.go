package inventory

func lineValue(item *Item) int64 {
	return item.PriceCents * int64(item.Quantity)
}
