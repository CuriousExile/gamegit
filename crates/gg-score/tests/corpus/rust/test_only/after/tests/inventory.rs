use crate::inventory::{Inventory, Item};

fn widget(quantity: u32) -> Item {
    Item {
        sku: "w-1".into(),
        name: "Widget".into(),
        quantity,
        unit_price_cents: 250,
    }
}

#[test]
fn adding_twice_accumulates() {
    let mut inv = Inventory::new();
    inv.add(widget(2)).unwrap();
    inv.add(widget(3)).unwrap();
    assert_eq!(inv.available("w-1"), 5);
}

#[test]
fn empty_sku_is_rejected() {
    let mut inv = Inventory::new();
    let mut item = widget(1);
    item.sku.clear();
    assert!(inv.add(item).is_err());
}

#[test]
fn value_is_price_times_quantity() {
    let mut inv = Inventory::new();
    inv.add(widget(4)).unwrap();
    if inv.total_value_cents() != 1000 {
        panic!("wrong value");
    }
}
