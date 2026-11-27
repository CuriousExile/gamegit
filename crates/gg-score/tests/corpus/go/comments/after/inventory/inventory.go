package inventory

import (
	"errors"
	"sort"
)

var ErrInvalidSKU = errors.New("invalid sku")

// Item is a stocked article.
// Prices are in cents.
type Item struct {
	SKU        string
	Name       string
	Quantity   int
	PriceCents int64
}

type Inventory struct {
	items    map[string]*Item
	reserved map[string]int
}

func New() *Inventory {
	return &Inventory{items: map[string]*Item{}, reserved: map[string]int{}}
}

func (inv *Inventory) Add(item Item) error {
	if item.SKU == "" {
		return ErrInvalidSKU
	}
	if existing, ok := inv.items[item.SKU]; ok {
		existing.Quantity += item.Quantity
		return nil
	}
	inv.items[item.SKU] = &item
	return nil
}

// Available returns stock minus reservations.
func (inv *Inventory) Available(sku string) int { // never negative
	total := 0
	if item, ok := inv.items[sku]; ok {
		total = item.Quantity
	}
	held := inv.reserved[sku]
	if held > total {
		return 0
	}
	return total - held
}

func (inv *Inventory) SKUs() []string {
	out := make([]string, 0, len(inv.items))
	for sku := range inv.items {
		out = append(out, sku)
	}
	sort.Strings(out)
	return out
}

func (inv *Inventory) TotalValueCents() int64 {
	/* accumulate */ var sum int64
	for _, item := range inv.items {
		sum += lineValue(item)
	}
	return sum
}

func lineValue(item *Item) int64 {
	return item.PriceCents * int64(item.Quantity)
}
