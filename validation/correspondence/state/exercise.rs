// Same annotated files as the verifier sees. Each input line selects an
// invocation. The output is the result and then every mutable scalar leaf.
include!("cases.rs");
mod rejected;

use std::collections::HashSet;
use std::io::{self, BufRead, Write};

fn run(name: &str, args: &[i16]) -> String {
    let flag = |i: usize| match args[i] {
        0 => false,
        1 => true,
        _ => panic!("bad flag"),
    };
    match name {
        "permit" => permit(flag(0), flag(1)).to_string(),
        "chain" | "bad_call" | "bad_result" => {
            let f = match name {
                "chain" => chain,
                "bad_call" => bad_call,
                _ => bad_result,
            };
            f(flag(0), flag(1), flag(2)).to_string()
        }
        "replace" | "flip" | "twice" => {
            let mut x = flag(0);
            let r = match name {
                "replace" => replace(&mut x, flag(1)),
                "flip" => flip(&mut x),
                _ => twice(&mut x),
            };
            format!("{r} {x}")
        }
        "route" | "misroute" => {
            let (mut a, mut b) = (flag(0), flag(1));
            let f = if name == "route" { route } else { misroute };
            let r = f(&mut a, &mut b, flag(2), flag(3));
            format!("{r} {a} {b}")
        }
        "captured" => {
            let mut pair = [flag(0), flag(1)];
            let r = captured(&mut pair, flag(2), flag(3));
            format!("{r} {} {}", pair[0], pair[1])
        }
        "mark" | "bad_start" | "bad_step" => {
            let mut x = flag(0);
            let f = match name {
                "mark" => mark,
                "bad_start" => bad_start,
                _ => bad_step,
            };
            let r = f(&mut x, args[1].try_into().unwrap());
            format!("{r} {x}")
        }
        "clear" | "flush" | "skip" | "direct" => {
            let mut s: HashSet<bool> = [false, true]
                .into_iter()
                .filter(|&k| flag(k as usize))
                .collect();
            match name {
                "clear" => clear(&mut s),
                "flush" => flush(&mut s),
                "skip" => skip(&mut s, flag(2)),
                _ => rejected::direct(&mut s),
            }
            format!("() {} {}", s.contains(&false), s.contains(&true))
        }
        "lesser::<i8>" => {
            lesser::<i8>(args[0].try_into().unwrap(), args[1].try_into().unwrap()).to_string()
        }
        "lesser::<u8>" => {
            lesser::<u8>(args[0].try_into().unwrap(), args[1].try_into().unwrap()).to_string()
        }
        "byte" => byte(args[0].try_into().unwrap()).to_string(),
        "signed" => signed(args[0].try_into().unwrap()).to_string(),
        "end::<1>" => end([flag(0)]).to_string(),
        "end::<2>" => end([flag(0), flag(1)]).to_string(),
        "one" => one(flag(0)).to_string(),
        "two" => two(flag(0), flag(1)).to_string(),
        _ => panic!("bad name"),
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut words = line.split_whitespace();
        let name = words.next().unwrap();
        let args: Vec<i16> = words.map(|w| w.parse().unwrap()).collect();
        let observed =
            std::panic::catch_unwind(|| run(name, &args)).unwrap_or_else(|_| "panic".into());
        writeln!(output, "{observed}").unwrap();
    }
}
