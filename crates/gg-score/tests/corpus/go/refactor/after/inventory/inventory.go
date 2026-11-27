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
	var total int
	if item := inv.items[sku]; item != nil {
		total = item.Quantity
	}
	return max(total-inv.reserved[sku], 0)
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
		sum += lineValue(item)
	}
	return sum
}

func lineValue(item *Item) int64 {
	return item.PriceCents * int64(item.Quantity)
}
