//! Exact two's-complement operations on machine values. All intermediate
//! arithmetic is over mathematical integers, including widths of 128 bits.
use crate::{
    ir::{Expr, MachineInt, Op, bounds},
    mir_data::Ty,
};
use anyhow::{Result, bail, ensure};

fn machine(ty: &Ty, pointer_width: u8) -> Result<MachineInt> {
    let Ty::Int(name) = ty else {
        bail!("unsupported bitwise operand {ty:?}")
    };
    bounds(name, pointer_width)
}

/// Translate the destination interval to [0, 2^w), take Euclidean remainder
/// there and translate back. Rust's signed remainder can be negative.
pub(super) fn narrow(x: Expr, target: MachineInt) -> Expr {
    let modulus = target.modulus();
    let r = x
        .binary(Op::Sub, Expr::Int(target.min))
        .binary(Op::Rem, modulus.clone());
    r.clone()
        .binary(Op::Lt, Expr::Int(0))
        .ite(r.clone().binary(Op::Add, modulus), r)
        .binary(Op::Add, Expr::Int(target.min))
}

fn complement(t: MachineInt, x: Expr) -> Expr {
    let top = if t.min < 0 {
        Expr::Int(-1)
    } else {
        Expr::unsigned(t.max)
    };
    top.binary(Op::Sub, x)
}

pub(super) fn not(ty: &Ty, x: Expr, width: u8) -> Result<Expr> {
    let t = machine(ty, width)?;
    if let Some(raw) = literal(&x, t) {
        return t.pattern(ones(t) ^ raw);
    }
    Ok(complement(t, x))
}

fn ones(t: MachineInt) -> u128 {
    u128::MAX >> (128 - t.bits)
}

/// Accept the literal representations used by the IR, including a negated
/// signed literal and the canonical sum used above i128::MAX.
fn literal(value: &Expr, t: MachineInt) -> Option<u128> {
    let n = match value {
        Expr::Int(n) => *n,
        Expr::Binary(Op::Sub, a, b) if **a == Expr::Int(0) => {
            let Expr::Int(n) = **b else { return None };
            n.checked_neg()?
        }
        Expr::Binary(Op::Add, _, b) if t.min == 0 && t.bits == 128 => {
            let Expr::Int(n) = **b else { return None };
            let raw = (1u128 << 127).checked_add(n.try_into().ok()?)?;
            return (*value == Expr::unsigned(raw)).then_some(raw);
        }
        _ => return None,
    };
    (n >= t.min && (n < 0 || (n as u128) <= t.max)).then_some((n as u128) & ones(t))
}

fn pow2(k: u32) -> Expr {
    Expr::unsigned(1u128 << k)
}

/// Keep each contiguous run of set bits. For a signed source, subtracting
/// MIN toggles its sign bit and leaves every lower bit alone. Undo that bias
/// exactly when the sign bit passes through the mask.
fn intersection(t: MachineInt, x: Expr, mask: u128) -> Expr {
    let unsigned = if t.min < 0 {
        x.binary(Op::Sub, Expr::Int(t.min))
    } else {
        x
    };
    let mut remaining = mask;
    let mut result = None;
    while remaining != 0 {
        let low = remaining.trailing_zeros();
        let len = (remaining >> low).trailing_ones();
        let mut segment = unsigned.clone();
        if low > 0 {
            segment = segment.binary(Op::Div, pow2(low));
        }
        if low + len < u32::from(t.bits) {
            segment = segment.binary(Op::Rem, pow2(len));
        }
        if low > 0 {
            segment = segment.binary(Op::Mul, pow2(low));
        }
        result = Some(match result {
            None => segment,
            Some(previous) => Expr::binary(previous, Op::Add, segment),
        });
        remaining &= remaining.wrapping_add(1u128 << low);
    }
    let retained = result.unwrap_or(Expr::Int(0));
    if t.min < 0 && mask > t.max {
        retained.binary(Op::Add, Expr::Int(t.min))
    } else {
        retained
    }
}

pub(super) fn mask(op: &str, ty: &Ty, x: Expr, y: Expr, width: u8) -> Result<Expr> {
    let t = machine(ty, width)?;
    ensure!(
        matches!(op, "BitAnd" | "BitOr" | "BitXor"),
        "unsupported bitwise operation {op}"
    );
    if x == y {
        return Ok(if op == "BitXor" { Expr::Int(0) } else { x });
    }
    let (x, mask) = if let Some(c) = literal(&y, t) {
        (x, c)
    } else if let Some(c) = literal(&x, t) {
        (y, c)
    } else {
        bail!("unsupported {op}: expected an integer constant mask")
    };
    if mask == 0 {
        return Ok(if op == "BitAnd" { Expr::Int(0) } else { x });
    }
    if mask == ones(t) {
        return Ok(match op {
            "BitAnd" => x,
            "BitOr" => t.pattern(mask)?,
            _ => complement(t, x),
        });
    }
    if op == "BitAnd" {
        return Ok(intersection(t, x, mask));
    }
    // For each bit, OR = x + y - AND and XOR = x + y - 2*AND.
    // These identities also hold with a negative weight for the sign bit.
    let common = intersection(t, x.clone(), mask);
    let overlap = if op == "BitXor" {
        common.binary(Op::Mul, Expr::Int(2))
    } else {
        common
    };
    Ok(x.binary(Op::Add, t.pattern(mask)?).binary(Op::Sub, overlap))
}

pub(super) fn shift(
    op: &str,
    lhs: &Ty,
    rhs: &Ty,
    x: Expr,
    y: Expr,
    width: u8,
) -> Result<(Expr, Expr)> {
    let t = machine(lhs, width)?;
    let count_ty = machine(rhs, width)?;
    ensure!(
        matches!(op, "Shl" | "Shr"),
        "unsupported shift operation {op}"
    );
    let Some(raw) = literal(&y, count_ty) else {
        bail!("unsupported nonconstant shift count")
    };
    if raw > count_ty.max || raw >= u128::from(t.bits) {
        // The caller emits this mandatory safety goal and assumes it only
        // afterwards. No continuation is reachable for a bad constant count.
        return Ok((Expr::Int(0), Expr::Bool(false)));
    }
    let k = raw as u32;
    let result = match (op, k, t.min < 0) {
        (_, 0, _) => x,
        ("Shl", _, false) => x
            .binary(Op::Rem, pow2(u32::from(t.bits) - k))
            .binary(Op::Mul, pow2(k)),
        ("Shl", _, true) => narrow(x.binary(Op::Mul, pow2(k)), t),
        ("Shr", _, false) => x.binary(Op::Div, pow2(k)),
        // MIN is divisible by 2^k. Shift the dividend into a nonnegative
        // interval to get floor division even for negative odd values.
        _ => x
            .binary(Op::Sub, Expr::Int(t.min))
            .binary(Op::Div, pow2(k))
            .binary(Op::Add, Expr::Int(t.min >> k)),
    };
    Ok((result, Expr::Bool(true)))
}

#[cfg(test)]
mod tests;
