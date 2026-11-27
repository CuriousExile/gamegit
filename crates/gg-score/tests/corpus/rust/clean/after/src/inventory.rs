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
        let total = self.items.get(sku).map(|i| i.quantity).unwrap_or(0);
        let held = self.reserved.get(sku).copied().unwrap_or(0);
        total.saturating_sub(held)
    }

    pub fn total_value_cents(&self) -> u64 {
        let mut sum = 0;
        for item in self.items.values() {
            sum += line_value(item);
        }
        sum
    }
}

pub fn discounted_price(item: &Item, quantity: u32, member: bool) -> u64 {
    let base = item.unit_price_cents * quantity as u64;
    let percent = match quantity {
        0..=9 => 0,
        10..=49 => 5,
        _ => 10,
    };
    let percent = if member { percent + 5 } else { percent };
    base - base * percent / 100
}

fn line_value(item: &Item) -> u64 {
    item.unit_price_cents * item.quantity as u64
}
