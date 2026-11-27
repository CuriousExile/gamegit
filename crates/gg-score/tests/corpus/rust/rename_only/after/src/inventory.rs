use std::collections::BTreeMap;

use crate::error::StockError;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub sku: String,
    pub name: String,
    pub quantity: u32,
    pub unit_price_cents: u64,
}

#[derive(Debug, Default)]
pub struct Inventory {
    items: BTreeMap<String, Item>,
    reserved: BTreeMap<String, u32>,
}

impl Inventory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, item: Item) -> Result<(), StockError> {
        if item.sku.is_empty() {
            return Err(StockError::InvalidSku);
        }
        match self.items.get_mut(&item.sku) {
            Some(existing) => existing.quantity += item.quantity,
            None => {
                self.items.insert(item.sku.clone(), item);
            }
        }
        Ok(())
    }

    pub fn available(&self, sku: &str) -> u32 {
        let on_hand = self.items.get(sku).map(|i| i.quantity).unwrap_or(0);
        let reserved_qty = self.reserved.get(sku).copied().unwrap_or(0);
        on_hand.saturating_sub(reserved_qty)
    }

    pub fn total_value_cents(&self) -> u64 {
        let mut acc = 0;
        for entry in self.items.values() {
            acc += stock_value_of(entry);
        }
        acc
    }
}

fn stock_value_of(item: &Item) -> u64 {
    item.unit_price_cents * item.quantity as u64
}
