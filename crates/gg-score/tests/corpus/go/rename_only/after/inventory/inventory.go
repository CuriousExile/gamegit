package inventory

import (
	"errors"
	"sort"
)

var ErrInvalidSKU = errors.New("invalid sku")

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

func (inv *Inventory) Available(sku string) int {
	onHand := 0
	if it, found := inv.items[sku]; found {
		onHand = it.Quantity
	}
	hold := inv.reserved[sku]
	if hold > onHand {
		return 0
	}
	return onHand - hold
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
	var sum int64
	for _, item := range inv.items {
		sum += stockValueOf(item)
	}
	return sum
}

func stockValueOf(item *Item) int64 {
	return item.PriceCents * int64(item.Quantity)
}
