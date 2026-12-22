use provably::prelude::*;

#[ensures(forall(0, 2, |row| forall(0, 2, |column| matrix[row][column] == old(matrix[column][row]))))]
pub fn transpose(matrix: &mut [[u8; 2]; 2]) {
    let saved = matrix[0][1];
    matrix[0][1] = matrix[1][0];
    matrix[1][0] = saved;
}

#[ensures(exists(0, 2, |i| result == pair[i] && forall(0, 2, |j| pair[j] <= pair[i])))]
pub fn greatest(pair: [i8; 2]) -> i8 {
    if pair[0] < pair[1] { pair[1] } else { pair[0] }
}

#[ensures(forall(0, 3, |i| exists(0, 3, |j| result[j] == items[i])))]
#[ensures(result[0] == items[1] && result[1] == items[2] && result[2] == items[0])]
pub fn rotate(items: [u16; 3]) -> [u16; 3] {
    [items[1], items[2], items[0]]
}
