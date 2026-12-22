use provably::prelude::*;

pub struct Point {
    pub x: u8,
    pub y: u8,
}

#[ensures(p.x == old(p.y) && p.y == old(p.x))]
pub fn flip(p: &mut Point) {
    let x = p.x;
    p.x = p.y;
    p.y = x;
}

#[requires(i < 2)]
#[ensures(p[i].x == old(p[i].y) && p[i].y == old(p[i].x))]
#[ensures(p[1 - i].x == old(p[1 - i].x) && p[1 - i].y == old(p[1 - i].y))]
pub fn point_array(p: &mut [Point; 2], i: usize) {
    let chosen = &mut p[i];
    flip(chosen);
}

#[requires(i < 2)]
#[ensures(p[i].x == old(p[i].y) && p[i].y == old(p[i].x))]
#[ensures(p[1 - i].x == old(p[1 - i].x) && p[1 - i].y == old(p[1 - i].y))]
pub fn point_array_wrong(p: &mut [Point; 2], i: usize) {
    let chosen = &mut p[1 - i];
    flip(chosen);
}
#[ensures(*x == 7)]
pub fn set(x: &mut u8) {
    *x = 7;
}

#[requires(i < 2)]
#[ensures(p[i] == 7)]
#[ensures(p[1 - i] == old(p[1 - i]))]
pub fn store(p: &mut [u8; 2], i: usize) {
    set(&mut p[i]);
}

#[requires(i < 2)]
#[ensures(p[i] == 7)]
#[ensures(p[1 - i] == old(p[1 - i]))]
pub fn store_wrong(p: &mut [u8; 2], i: usize) {
    set(&mut p[1 - i]);
}

#[provably::requires(a.len() <= 3 && n <= 3)]
#[provably::ensures(a.len() == (if old(a.len()) < n { old(a.len()) } else { n }) && a.prefix_eq(old(a), a.len()) && result == a.all_equal())]
pub fn case_7(a: &mut Vec<bool>, n: usize) -> bool {
    let x = a.len() < 2 || (a[0] == a[1] && (a.len() < 3 || a[1] == a[2]));
    a.truncate(n);
    x
}
