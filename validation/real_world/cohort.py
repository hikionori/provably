"""The fixed source cohort and proposed contracts, indexed by original line."""

import re
from dataclasses import dataclass


@dataclass(frozen=True)
class Project:
    version: str
    sha256: str
    # Inclusive ranges for production definitions within src/. Always compile
    # complete files, even where only some functions are verification roots.
    regions: dict[str, list[tuple[int, int]]]
    count: int
    # Independent small adoption target for the timed --function command.
    first: str
    first_lines: tuple[int, ...]


PROJECTS = {
    "anstyle": Project(
        "1.0.15", "6c7a9e344b352bef7873e51ff425c2f90d5aa2a252db2b84289c93ff30beb3d7",
        {"color.rs": [(1, 643)]}, 53, "color::Ansi256Color::into_ansi", (371, 377),
    ),
    "clap_lex": Project(
        "1.1.2", "e0921b3876b3a1df8a1c9f912e7f94342458022c2e84288015893d83c4d62a79",
        {"lib.rs": [(1, 526)]}, 34, "ArgCursor::new", (281,),
    ),
    "itoa": Project(
        "1.0.19", "3bd1574e617a9a6c1f8f8181bd7e841e1f20e4277607ef28945765188d6284d4",
        {"lib.rs": [(1, 114), (217, 254), (328, 472)], "u128_ext.rs": [(1, 22)]},
        10, "divmod100", (231,),
    ),
    "regex-syntax": Project(
        "0.8.12", "d902046e6a28a1e4c3cab97258a0ce11e994903f01c2d97a9447a0b3df85f4f6",
        {"utf8.rs": [(1, 454)]}, 21, "utf8::ScalarRange::is_ascii", (408, 426),
    ),
    "serde_json": Project(
        "1.0.157", "debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc",
        {"lexical/exponent.rs": [(1, 50)]}, 3, "lexical::exponent::into_i32", (10,),
    ),
    "strsim": Project(
        "0.11.1", "7da8b5736845d9f2fcb837ea5d9e2628564b3b043a70948a3f0b778838c5fb4f",
        {"lib.rs": [(1, 755)]}, 29, "flat_index", (341,),
    ),
    "utf8parse": Project(
        "0.2.2", "06abde3611657adf66d383f00b093d7faecc7fa57071cce2578660c9f1010821",
        {"lib.rs": [(24, 92)], "types.rs": [(1, 100)]}, 4, "Parser::new", (39,),
    ),
}


# Structural follow-ups always retain the original attempted contracts.
# Each substitution occupies one source line. Only serde_json adds helpers.
REWRITES = {
    "regex-syntax": "utf8.rs",
    "itoa": "u128_ext.rs",
    "serde_json": "lexical/exponent.rs",
}

SATURATION = """
#[provably::requires(digits >= 0)]
#[provably::ensures(result == if value + digits > 2147483647 { 2147483647 } else { value + digits })]
fn add_digits(value: i32, digits: i32) -> i32 {
    if value > i32::MAX - digits { i32::MAX } else { value + digits }
}

#[provably::requires(digits >= 0)]
#[provably::ensures(result == if value - digits < -2147483648 { -2147483648 } else { value - digits })]
fn subtract_digits(value: i32, digits: i32) -> i32 {
    if value < i32::MIN + digits { i32::MIN } else { value - digits }
}
"""


def rewrite(name, source):
    if name == "itoa":
        return re.sub(r"u128::from\((\w+)\)", r"(\1 as u128)", source)
    if name == "regex-syntax":
        return re.sub(r"u8::try_from\((self\.\w+)\)\.unwrap\(\)", r"\1 as u8", source)
    if name == "serde_json":
        return (
            source.replace(
                "exponent.saturating_sub(fraction_start).saturating_sub(1)",
                "subtract_digits(subtract_digits(exponent, fraction_start), 1)",
            )
            .replace("exponent.saturating_add(", "add_digits(exponent, ")
            .replace("exponent.saturating_sub(", "subtract_digits(exponent, ")
            + SATURATION
        )
    raise ValueError(name)


# Each string becomes one #[provably::...] attribute. These replace the
# safety-only marker on the corresponding definitions. No assumptions.
CONTRACTS = {
    "anstyle": {
        ("color.rs", 278): ["ensures(((result as u8) >= 8) == yes)"],
        ("color.rs", 322): ["ensures(result == ((self as u8) >= 8))"],
        ("color.rs", 371): ["ensures(result == self.0)"],
        ("color.rs", 377): ["ensures(result.is_some() == (self.0 < 16))"],
        ("color.rs", 401): ["ensures(result.0 < 16)"],
        ("color.rs", 461): ["ensures(result.0 == inner)"],
        ("color.rs", 495): ["ensures(result == self.0)"],
        ("color.rs", 501): ["ensures(result == self.1)"],
        ("color.rs", 507): ["ensures(result == self.2)"],
        ("color.rs", 562): [
            "ensures(result.0 == inner.0 && result.1 == inner.1 && result.2 == inner.2)"
        ],
        ("color.rs", 589): [
            "requires(self.len <= 16)",
            "ensures(result.len == self.len + if code >= 100 { 3 } else if code >= 10 { 2 } else { 1 })",
        ],
    },
    "clap_lex": {
        ("lib.rs", 188): ["ensures(result.cursor == 0)"],
        ("lib.rs", 281): ["ensures(result.cursor == 0)"],
        ("lib.rs", 492): ["ensures(implies(arg.len() == 0, result))"],
    },
    "itoa": {
        ("lib.rs", 231): [
            "requires(value < 10000)",
            "ensures(result.0 * 100 + result.1 == value && result.1 < 100)",
        ],
        ("lib.rs", 456): [
            "ensures(result.0 * 10000000000000000 + result.1 == n && result.1 < 10000000000000000)",
        ],
        ("u128_ext.rs", 7): ["ensures(implies(x == 0 || y == 0, result == 0))"],
    },
    "regex-syntax": {
        ("utf8.rs", 149): ["ensures(1 <= result && result <= 4)"],
        ("utf8.rs", 226): ["ensures(result.start == start && result.end == end)"],
        ("utf8.rs", 231): ["ensures(result == (self.start <= b && b <= self.end))"],
        ("utf8.rs", 396): [
            "ensures(result.is_some() == (self.start < 57344 && self.end > 55295))"
        ],
        ("utf8.rs", 408): ["ensures(result == (self.start <= self.end))"],
        ("utf8.rs", 414): [
            "ensures(result.is_some() == (self.start <= self.end && self.end <= 127))",
            "ensures(implies(result.is_some(), result.unwrap().start == self.start && result.unwrap().end == self.end))",
        ],
        ("utf8.rs", 426): ["ensures(result == (self.start <= self.end && self.end <= 127))"],
        ("utf8.rs", 445): [
            "requires(1 <= nbytes && nbytes <= 4)",
            "ensures(result == if nbytes == 1 { 127 } else if nbytes == 2 { 2047 } else if nbytes == 3 { 65535 } else { 1114111 })",
        ],
    },
    "serde_json": {
        ("lexical/exponent.rs", 10): [
            "ensures(result == if value > 2147483647 { 2147483647 } else { value })"
        ],
        ("lexical/exponent.rs", 24): [
            "ensures(if integer_digits == 0 { result <= exponent } else { result >= exponent })",
            "ensures(implies(integer_digits == 1, result == exponent))",
        ],
        ("lexical/exponent.rs", 44): [
            "ensures(if fraction_digits > truncated { result <= exponent } else { result >= exponent })",
            "ensures(implies(fraction_digits == truncated, result == exponent))",
        ],
    },
    "strsim": {
        ("lib.rs", 84): ["ensures(implies(a.len() == 0 && b.len() == 0, result.is_ok()))"],
        ("lib.rs", 269): ["ensures(result <= a.len() + b.len())"],
        ("lib.rs", 341): [
            "requires(i + j * width <= 18446744073709551615)",
            "ensures(result == j * width + i)",
        ],
    },
    "utf8parse": {
        ("lib.rs", 39): ["ensures(result.point == 0)"],
        ("types.rs", 56): [
            "ensures(implies((self as u8) == 0 && byte < 128, (result.1 as u8) == 1))"
        ],
    },
}
