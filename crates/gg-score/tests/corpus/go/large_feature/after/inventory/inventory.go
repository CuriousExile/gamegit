package inventory

import (
	"errors"
	"fmt"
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

func (inv *Inventory) Reserve(sku string, quantity int) error {
	if quantity > inv.Available(sku) {
		return fmt.Errorf("only %d of %s available", inv.Available(sku), sku)
	}
	inv.reserved[sku] += quantity
	return nil
}

type Level int

const (
	Empty Level = iota
	Low
	Healthy
)

type Alert struct {
	SKU       string
	Remaining int
	Level     Level
}

func (inv *Inventory) Release(sku string, quantity int) {
	held, ok := inv.reserved[sku]
	if !ok {
		return
	}
	if quantity >= held {
		delete(inv.reserved, sku)
		return
	}
	inv.reserved[sku] = held - quantity
}

func (inv *Inventory) Ship(sku string, quantity int) (*Alert, error) {
	item, ok := inv.items[sku]
	if !ok {
		return nil, ErrInvalidSKU
	}
	if quantity > inv.reserved[sku] {
		return nil, fmt.Errorf("%d of %s not reserved", quantity, sku)
	}
	item.Quantity -= quantity
	inv.Release(sku, quantity)
	return inv.alertFor(sku, 5), nil
}

func (inv *Inventory) LevelOf(sku string, low int) Level {
	switch n := inv.Available(sku); {
	case n == 0:
		return Empty
	case n <= low:
		return Low
	default:
		return Healthy
	}
}

func (inv *Inventory) alertFor(sku string, low int) *Alert {
	level := inv.LevelOf(sku, low)
	if level == Healthy {
		return nil
	}
	return &Alert{SKU: sku, Remaining: inv.Available(sku), Level: level}
}

func (inv *Inventory) LowStock(low int) []Alert {
	var alerts []Alert
	for _, sku := range inv.SKUs() {
		if a := inv.alertFor(sku, low); a != nil {
			alerts = append(alerts, *a)
		}
	}
	return alerts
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
