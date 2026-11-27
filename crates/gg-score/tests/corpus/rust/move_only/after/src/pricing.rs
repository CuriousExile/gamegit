use crate::inventory::Item;

fn line_value(item: &Item) -> u64 {
    item.unit_price_cents * item.quantity as u64
}
