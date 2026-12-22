use provably::prelude::*;

#[derive(Verify)]
#[invariant(self.used <= self.capacity)]
pub struct Storage {
    pub used: u64,
    pub capacity: u64,
}

impl Storage {
    #[ensures(result.used == 0 && result.capacity == capacity)]
    pub fn new(capacity: u64) -> Self {
        Self { used: 0, capacity }
    }

    #[ensures(result + self.used == self.capacity)]
    pub fn remaining(&self) -> u64 {
        self.capacity - self.used
    }

    #[requires(amount <= self.capacity - self.used)]
    #[ensures(self.used == old(self.used) + amount)]
    #[ensures(self.capacity == old(self.capacity))]
    pub fn allocate(&mut self, amount: u64) {
        self.used += amount;
    }

    #[requires(amount <= self.used)]
    #[ensures(self.used + amount == old(self.used))]
    #[ensures(self.capacity == old(self.capacity))]
    pub fn release(&mut self, amount: u64) {
        let counter = &mut self.used;
        let slot = &mut *counter;
        *slot -= amount;
    }

    #[ensures(self.capacity == 0 && self.used == 0)]
    pub fn reset(&mut self) {
        // The invariant may be temporarily open between the two writes.
        self.capacity = 0;
        self.used = 0;
    }
}

pub struct Pool {
    pub primary: Storage,
    pub spare: Storage,
}

#[requires(amount <= pool.primary.capacity - pool.primary.used)]
#[ensures(pool.primary.used == old(pool.primary.used) + amount)]
#[ensures(pool.primary.capacity == old(pool.primary.capacity))]
#[ensures(pool.spare.used == old(pool.spare.used))]
#[ensures(pool.spare.capacity == old(pool.spare.capacity))]
pub fn reserve(pool: &mut Pool, amount: u64) {
    pool.primary.allocate(amount);
}

#[ensures(result.is_some() == enabled)]
pub fn provision(capacity: u64, enabled: bool) -> Option<Storage> {
    if enabled {
        Some(Storage::new(capacity))
    } else {
        None
    }
}
