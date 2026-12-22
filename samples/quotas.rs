use provably::prelude::*;

#[derive(Verify)]
#[invariant(self.used <= self.limit)]
#[invariant(implies(self.suspended, self.used == 0))]
pub struct Quota {
    pub used: u16,
    pub limit: u16,
    pub suspended: bool,
}

#[requires(!quota.suspended)]
#[requires(amount <= quota.limit - quota.used)]
#[ensures(quota.used == old(quota.used) + amount)]
#[frame(quota.limit)]
#[frame(quota.suspended)]
pub fn charge(quota: &mut Quota, amount: u16) {
    quota.used += amount;
}

#[requires(slot < 3)]
#[requires(!accounts[slot].suspended)]
#[requires(amount <= accounts[slot].limit - accounts[slot].used)]
#[ensures(accounts[slot].used == old(accounts[slot].used) + amount)]
#[ensures(forall(0, 3, |j| implies(j != slot, accounts[j].used == old(accounts[j].used))))]
#[ensures(forall(0, 3, |j| accounts[j].limit == old(accounts[j].limit)))]
#[ensures(forall(0, 3, |j| accounts[j].suspended == old(accounts[j].suspended)))]
pub fn reserve(accounts: &mut [Quota; 3], slot: usize, amount: u16) {
    charge(&mut accounts[slot], amount);
}

#[requires(slot < 3)]
#[ensures(accounts[slot].suspended && accounts[slot].used == 0)]
#[ensures(forall(0, 3, |j| accounts[j].limit == old(accounts[j].limit)))]
#[ensures(forall(0, 3, |j| implies(j != slot, accounts[j].used == old(accounts[j].used))))]
#[ensures(forall(0, 3, |j| implies(j != slot, accounts[j].suspended == old(accounts[j].suspended))))]
pub fn suspend(accounts: &mut [Quota; 3], slot: usize) {
    let limit = accounts[slot].limit;
    accounts[slot] = Quota {
        used: 0,
        limit,
        suspended: true,
    };
}

#[requires(slot < 3)]
#[ensures(implies(accounts[slot].suspended, result == 0))]
#[ensures(implies(!accounts[slot].suspended, result + accounts[slot].used == accounts[slot].limit))]
pub fn available(accounts: &[Quota; 3], slot: usize) -> u16 {
    let account = &accounts[slot];
    if account.suspended {
        0
    } else {
        account.limit - account.used
    }
}

#[requires(i < 3 && zone < 2)]
#[ensures(audit[i][zone].0 == units)]
#[ensures(audit[i][zone].1 == old(audit[i][zone].1))]
#[ensures(forall(0, 3, |j| implies(j != i, audit[j][zone].0 == old(audit[j][zone].0))))]
pub fn record(audit: &mut [[(u16, bool); 2]; 3], i: usize, zone: usize, units: u16) {
    let quantity = &mut audit[i][zone].0;
    *quantity = units;
}
