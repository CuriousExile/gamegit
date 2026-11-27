package inventory

import "testing"

func widget(q int) Item {
	return Item{SKU: "w-1", Name: "Widget", Quantity: q, PriceCents: 250}
}

func TestAddAccumulates(t *testing.T) {
	inv := New()
	_ = inv.Add(widget(2))
	_ = inv.Add(widget(3))
	if got := inv.Available("w-1"); got != 5 {
		t.Fatalf("available = %d, want 5", got)
	}
}

func TestEmptySKURejected(t *testing.T) {
	item := widget(1)
	item.SKU = ""
	if err := New().Add(item); err == nil {
		t.Fatal("expected error")
	}
}

func TestValue(t *testing.T) {
	inv := New()
	_ = inv.Add(widget(4))
	if inv.TotalValueCents() != 1000 {
		t.Error("wrong value")
	}
}
