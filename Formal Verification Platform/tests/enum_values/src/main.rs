//! The values a place holds when its *type* is the only thing that says what it is.
//!
//! Four shapes used to leave the obligation downstream of them undecided, and all
//! four are things the program does say, just not in a place this analysis used to
//! read:
//!
//!   * `Kind as u32` is a cast of an enum's discriminant. The place's type is not
//!     an integer, so the cast had no operand at all — but the variant count bounds
//!     the number, and `scaled` is decided because of that bound.
//!   * `NonZeroU32::get()` is a plain field read whose *type* excludes zero. Reading
//!     it as an arbitrary `u32` would leave `100 / n` a division-by-zero question
//!     the program has already answered; `divided` is proved without an extra side
//!     condition anywhere.
//!   * `Cell::get()` returns a value of the cell's own type. Naming the storage
//!     behind a shared `&Cell` would be the aliasing question, so the *result* is
//!     named instead: an arbitrary `u8`, which is exactly what a `Cell<u8>` can
//!     hold. `doubled` multiplies it in a wider type and stays proved.
//!   * a same-crate callee returning an aggregate — a tuple, or a `Result` whose
//!     variant its own body settles. `difference` reads both halves of the tuple and
//!     `after` reads a payload off a known variant; both are decided from the
//!     callee's body rather than from a free symbol.
//!
//! The boundary is `from_map`: a receiver produced by a body this analysis does not
//! read is still undecided, and the report says so rather than guessing. That half
//! is what keeps the four above from being "the analysis decided something"; a
//! model that read an unknown map lookup as a number would prove `from_map` and be
//! wrong about every caller that does not use the same map.

use std::cell::Cell;
use std::collections::HashMap;
use std::num::NonZeroU32;

/// A bare enum: the discriminant is the only thing a cast of it can mean.
#[derive(Clone, Copy)]
pub enum Kind {
    Empty,
    Small,
    Large,
}

/// A callee returning a tuple, so its result is two places rather than one value.
fn split(x: u32) -> (u32, u32) {
    (x / 2, x / 4)
}

/// A callee whose body settles the variant it returns: `Ok`, on every path.
fn first(x: u8) -> Result<u32, u8> {
    Ok(x as u32)
}

/// The cast: `rank <= 2`, so `rank * 100` cannot leave `u32`.
pub fn scaled(kind: Kind) -> u32 {
    let rank = kind as u32;
    rank * 100
}

/// The divisor is a `NonZeroU32`: neither a division by zero nor `i32::MIN / -1`
/// is a state this program can be in.
pub fn divided(n: NonZeroU32) -> u32 {
    100 / n.get()
}

/// The cell holds an arbitrary `u8`; the multiplication happens in `u32`.
pub fn doubled(cell: &Cell<u8>) -> u32 {
    cell.get() as u32 * 2
}

/// The other direction of the same model: `cell.get() + 1` does overflow a `u8`
/// for a cell holding `255`, which is a state the program can be in. Deciding the
/// read means deciding this too — as a `FAIL` with a witness, not as a question.
pub fn incremented(cell: &Cell<u8>) -> u8 {
    cell.get() + 1
}

/// A payload read off a variant the callee's own body settles.
pub fn after(x: u8) -> u32 {
    match first(x) {
        Ok(value) => value + 1,
        Err(_) => 0,
    }
}

/// Both halves of a tuple return: `b == a / 2`, so `a - b` cannot underflow.
pub fn difference(x: u32) -> u32 {
    let (a, b) = split(x);
    a - b
}

/// The boundary: the map lookup is a body this analysis does not read, so the
/// increment after it stays undecided instead of being claimed.
pub fn from_map(map: &HashMap<u32, u32>, key: u32) -> u32 {
    let value = map.get(&key).copied().unwrap_or(7);
    value + 1
}

fn main() {
    println!("{}", scaled(Kind::Small));
    if let Some(n) = NonZeroU32::new(4) {
        println!("{}", divided(n));
    }
    println!("{}", doubled(&Cell::new(3)));
    println!("{}", incremented(&Cell::new(3)));
    println!("{}", after(7));
    println!("{}", difference(100));
    println!("{}", from_map(&HashMap::new(), 1));
}
