use std::collections::BTreeMap;

use crate::error::StockError;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub sku: String,
    pub name: String,
    pub quantity: u32,
    pub unit_price_cents: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockLevel {
    Empty,
    Low,
    Healthy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LowStockAlert {
    pub sku: String,
    pub remaining: u32,
    pub level: StockLevel,
}

#[derive(Debug, Default)]
pub struct Inventory {
    low_watermark: u32,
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

    pub fn with_low_watermark(low_watermark: u32) -> Self {
        Self { low_watermark, ..Self::default() }
    }

    pub fn reserve(&mut self, sku: &str, quantity: u32) -> Result<(), StockError> {
        if quantity > self.available(sku) {
            return Err(StockError::Insufficient {
                sku: sku.to_string(),
                requested: quantity,
            });
        }
        *self.reserved.entry(sku.to_string()).or_insert(0) += quantity;
        Ok(())
    }

    pub fn release(&mut self, sku: &str, quantity: u32) {
        if let Some(held) = self.reserved.get_mut(sku) {
            *held = held.saturating_sub(quantity);
            if *held == 0 {
                self.reserved.remove(sku);
            }
        }
    }

    pub fn ship(&mut self, sku: &str, quantity: u32) -> Result<Option<LowStockAlert>, StockError> {
        let item = self.items.get_mut(sku).ok_or(StockError::UnknownSku)?;
        let held = self.reserved.get(sku).copied().unwrap_or(0);
        if quantity > held {
            return Err(StockError::NotReserved);
        }
        item.quantity -= quantity;
        self.release(sku, quantity);
        Ok(self.check_level(sku))
    }

    pub fn level(&self, sku: &str) -> StockLevel {
        match self.available(sku) {
            0 => StockLevel::Empty,
            n if n <= self.low_watermark => StockLevel::Low,
            _ => StockLevel::Healthy,
        }
    }

    fn check_level(&self, sku: &str) -> Option<LowStockAlert> {
        let level = self.level(sku);
        if level == StockLevel::Healthy {
            return None;
        }
        Some(LowStockAlert { sku: sku.to_string(), remaining: self.available(sku), level })
    }

    pub fn low_stock_report(&self) -> Vec<LowStockAlert> {
        self.items.keys().filter_map(|sku| self.check_level(sku)).collect()
    }

    pub fn total_value_cents(&self) -> u64 {
        let mut sum = 0;
        for item in self.items.values() {
            sum += line_value(item);
        }
        sum
    }
}

fn line_value(item: &Item) -> u64 {
    item.unit_price_cents * item.quantity as u64
}
