#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if ((y + y) >= y) { (-(x + x)) } else { x }) - (x / 2)))]
pub fn a0017_edit(x: i8, y: i8) -> i8 { ((if (y > (y - y)) { x } else { (-(x + x)) }) - (x / 2)) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if ((y / 4) >= x) { y } else { (-(y + x)) }) - x))]
pub fn a0109_edit(x: i8, y: i8) -> i8 { ((if (x > (y % 4)) { (-(x + y)) } else { y }) - x) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (x > (1 % 3)) { y } else { 2 }) + 4))]
pub fn a0133_edit(x: i8, y: i8) -> i8 { (4 + (if ((1 / 3) >= x) { 2 } else { y })) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (((y + x) - 1) >= y) { y } else { ((y / 3) - x) }) + (y % 4)))]
pub fn a0189_edit(x: i8, y: i8) -> i8 { ((y % 4) + (if (y > (1 + (x + y))) { ((y / 3) - x) } else { y })) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (x > (y - (-x))) { x } else { (-(-3)) }) + (4 * 3)))]
pub fn a0257_edit(x: i8, y: i8) -> i8 { ((3 * 4) + (if (((-x) + y) >= x) { (-(-3)) } else { x })) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (((3 - y) * 4) >= (y * 3)) { (x + (-x)) } else { x }) - y))]
pub fn a0265_edit(x: i8, y: i8) -> i8 { ((if ((y / 3) > (4 * (3 - y))) { x } else { ((-x) + x) }) - y) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if ((x + (y % 2)) != (y - 3)) { x } else { (3 + x) }) - (y % 2)))]
pub fn a0365_edit(x: i8, y: i8) -> i8 { ((if ((y - 3) == (x - (y % 2))) { (x + 3) } else { x }) - (y % 2)) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (((-x) * 3) < y) { (y * 2) } else { (x - x) }) - y))]
pub fn a0389_edit(x: i8, y: i8) -> i8 { ((if (y <= (3 * (!x))) { (x - x) } else { (2 * y) }) - y) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (((y % 2) - x) < ((x / 3) + y)) { ((x + x) - y) } else { ((4 / 2) + 4) }) - (x - x)))]
pub fn a0537_edit(x: i8, y: i8) -> i8 { ((if ((y + (x % 3)) <= ((y % 2) - x)) { (4 + (4 / 2)) } else { ((x + x) - y) }) - (x - x)) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (((y * 4) / 2) <= y) { (x - x) } else { x }) + x))]
pub fn a0565_edit(x: i8, y: i8) -> i8 { (x + (if (y < ((y / 4) / 2)) { x } else { (x - x) })) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if (((2 / 3) - x) >= (y + y)) { (x - (y + y)) } else { ((y - x) + 4) }) - (1 - y)))]
pub fn a0589_edit(x: i8, y: i8) -> i8 { ((if ((y + y) > ((2 % 3) - x)) { (4 + (y - x)) } else { (x - (y + y)) }) - (1 - y)) }
#[provably::requires(-4 <= x && x <= 4 && -4 <= y && y <= 4)]
#[provably::ensures(result == ((if ((-x) < (y + (y % 2))) { ((2 - x) - x) } else { x }) + 2))]
pub fn a0637_edit(x: i8, y: i8) -> i8 { (2 + (if (((y / 2) + y) <= (-x)) { x } else { ((2 - x) - x) })) }
