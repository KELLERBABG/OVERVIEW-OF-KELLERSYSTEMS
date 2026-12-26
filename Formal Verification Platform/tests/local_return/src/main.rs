//! A same-crate helper's result is an expression, not a free symbol.
//!
//! Every function is analysed on its own body, so a call to another function of
//! this crate used to leave the destination place with no value: the obligation
//! downstream of it was reported `Undecided ... the result of the call to ... is
//! not modelled`, and nothing was proved either way. The body it calls is in this
//! crate, though, so the value *is* knowable — it is what that body computes from
//! the arguments the call passes.
//!
//! What this pins, and why each half is here:
//!
//!   * `refuted` is the finding. `add_many` cannot be called with a sum above the
//!     type's range under the guard, so `add_many(a, b) + 250` reaches a value
//!     above `u8::MAX` — a counterexample with a witness, not an undecided call.
//!     Read without the callee's body the sum is a free `u8`, which the analysis
//!     would refuse to decide; so this function is what fails if the model is
//!     removed, and it fails in the direction that matters: the report would go
//!     back to a `WARN` and the exit code back to `0`.
//!   * `proved` is the control, and the precision half of the contract:
//!     `half(x)` is `x / 2`, so under `x < 100` the sum is at most `49 + 200` and
//!     the addition cannot overflow. A model that read the callee's result as an
//!     arbitrary `u8` would report this one instead — a false positive bought for
//!     nothing.
//!   * `getter` is the shape the model exists for in real code: a getter that
//!     calls another getter, over a receiver this body cannot see. Its value is
//!     arithmetic on a receiver field, so the increment after it is decided.
//!
//! `mutated`/`caller_of_mutator` are the boundary, and the reason the model is
//! restricted to bodies that never store through a pointer: `mutate` writes
//! `*v = 250`, which is a value the caller's own copy of `v` must not keep. It is
//! *not* read as a value, so the call retires what it may have written and
//! `v + 240` stays a counterexample (`_7 = 250`). A model that inlined that body
//! would report the function as proved, which is the one failure shape this
//! whole analysis is built to avoid.
//!
//! The last group is about a callee that comes back from *more than one place*.
//! `bounded` returns `Err` on two paths and `Ok` on the third, and rustc fuses
//! those returns into one block whose `_0` is a `phi` with a different variant per
//! path. Both facts used to die in that merge — a merged value had no definition a
//! caller could carry, and a merged variant was kept only where every path agreed —
//! so `split_match` had nothing to split on. It is the finding now (`x + 5` plus
//! `250` leaves `u8`), `split_match_guarded` is the control whose guard makes the
//! `Ok` arm unreachable, `relay` pins the `?` a callee is written with
//! (`FromResidual::from_residual` is the failing variant by the operator's own
//! contract) with `relay_caller` reading it one call further out, and
//! `clamped`/`clamped_caller` pin a merged scalar: `+ 100` is proved only because
//! the merge carries the definition that says which arm produced the value.

/// The control's callee: `x / 2` cannot fail, and its result is at most `127`.
fn half(x: u8) -> u8 {
    x / 2
}

/// The finding's callee: the sum of two values under five, so it cannot wrap.
fn add_many(a: u8, b: u8) -> u8 {
    a.wrapping_add(b)
}

/// A proved caller: `half(x) <= 49`, so `+ 200` stays inside `u8`.
pub fn proved(x: u8) -> u8 {
    if x < 100 {
        half(x) + 200
    } else {
        0
    }
}

/// A refuted caller: `add_many(a, b) <= 8`, so `+ 250` leaves `u8` for `a = b = 4`.
pub fn refuted(a: u8, b: u8) -> u8 {
    if a < 5 && b < 5 {
        add_many(a, b) + 250
    } else {
        0
    }
}

struct Date {
    packed: i32,
}

impl Date {
    /// The inner getter, in the shape the standard library's own date types use.
    fn packed(&self) -> i32 {
        self.packed
    }

    /// The outer getter: a call to the inner one, shifted into the year.
    fn year(&self) -> i32 {
        self.packed() >> 13
    }
}

/// A getter over a receiver this body never sees: `(packed >> 13) + 1` cannot
/// overflow an `i32`, so the increment is a proof rather than a question.
pub fn getter(date: &Date) -> i32 {
    let year = date.year();
    year + 1
}

/// A callee that writes through its argument. It is deliberately *not* read as a
/// value: the write has to reach the caller.
pub fn mutate(v: &mut u8) {
    *v = 250;
}

/// The boundary: the write above is what `v` holds at the addition.
pub fn caller_of_mutator(x: u8) -> u8 {
    if x < 5 {
        let mut v = x + 1;
        mutate(&mut v);
        v + 240
    } else {
        0
    }
}

fn main() {
    println!("{}", proved(3));
    println!("{}", refuted(1, 1));
    println!("{}", getter(&Date { packed: 0 }));
    println!("{}", caller_of_mutator(1));
    println!("{}", split_match(1));
    println!("{}", split_match_guarded(1));
    println!("{}", relay_caller(1));
    println!("{}", clamped_caller(1));
    println!("{}", quarter_call(1));
    println!("{}", counted(1, 2));
    println!("{}", fused_count(1, 2));
    println!("{}", unwrapped_or(1));
    println!("{}", mapped_err(1));
    println!("{}", nested_caller(1));
}

// ---------------------------------------------------------------------------
// A callee that comes back from more than one place.
//
// `bounded` returns `Err` on two of its paths and `Ok` on the third; rustc fuses
// those returns into one block whose `_0` is a `phi`, and the variant differs per
// path. Both facts used to die in that merge — a merged value had no definition a
// caller could carry and a merged variant was kept only where every path agreed —
// so a `match` at the call site had nothing to split on.

type OutOfRange = bool;

/// Three ways back, two of them failures.
fn bounded(x: u8) -> Result<u8, OutOfRange> {
    if x < 10 {
        return Err(false);
    }
    if x > 200 {
        return Err(true);
    }
    Ok(x + 5)
}

/// The finding: the payload is `x + 5`, so `+ 250` leaves `u8` from `x = 10` on.
pub fn split_match(x: u8) -> u8 {
    match bounded(x) {
        Ok(v) => v + 250,
        Err(_) => 0,
    }
}

/// The control: under `x < 10` the callee can only answer `Err`, so the `Ok` arm
/// is unreachable and nothing is reported.
pub fn split_match_guarded(x: u8) -> u8 {
    if x < 10 {
        match bounded(x) {
            Ok(v) => v + 200,
            Err(_) => 0,
        }
    } else {
        0
    }
}

/// A `?` inside a callee: the early return is `FromResidual::from_residual`,
/// whose variant is `Err` by the operator's own contract.
fn relay(x: u8) -> Result<u8, OutOfRange> {
    let v = bounded(x)?;
    Ok(v.wrapping_add(1))
}

/// The `?` result read one call further out: `16 + 250` at `x = 10`.
pub fn relay_caller(x: u8) -> u8 {
    match relay(x) {
        Ok(v) => v + 250,
        Err(_) => 0,
    }
}

/// An early `return`: the value is a merged `phi` whose definition says which arm
/// produced it.
fn clamped(x: u8) -> u8 {
    if x > 200 {
        return 0;
    }
    x + 1
}

/// The caller's guard selects the arm `_0 = 0`, so `+ 100` cannot overflow —
/// decided only because the merge carries its definition.
pub fn clamped_caller(x: u8) -> u8 {
    if x > 200 {
        clamped(x) + 100
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Four shapes whose value is known only because of what the callee *is*.
//
// The first is a call spelled through a trait. `(x & 0x3F).quarter()` names
// `<u8 as Quarter>::quarter` — a trait item with no body — while the code that
// runs is the impl's. Reading the impl is what makes `+ 200` arithmetic on a
// number that cannot exceed 15.
//
// The next two are `Iterator::fuse` and `Iterator::count` over the range this
// state already tracks: a fused range counts `end - start`, clamped at zero, and
// a count used as a number is that arithmetic rather than an unknown `usize`.
//
// The last two are `unwrap_or` and `map_err`, which read the variant the receiver
// is known to hold: the payload on the success variant, the fallback otherwise,
// and, for `map_err`, the error's variant unchanged.

/// A trait whose method has no body of its own.
trait Quarter {
    fn quarter(self) -> u8;
}

impl Quarter for u8 {
    fn quarter(self) -> u8 {
        self / 4
    }
}

/// `x & 0x3F` is at most 63, so `quarter` is at most 15 and `+ 200` cannot
/// overflow — proved only because the impl's own body is read.
pub fn quarter_call(x: u8) -> u8 {
    (x & 0x3F).quarter() + 200
}

/// `count()` on a range is `end - start` (zero when the range is empty), so under
/// the guard this sum is at most 55 + 200.
pub fn counted(start: u8, end: u8) -> u8 {
    if end <= 55 {
        (start..end).count() as u8 + 200
    } else {
        0
    }
}

/// The same through `fuse`: the wrapper yields what the range yields, so the count
/// is the same number.
pub fn fused_count(start: u8, end: u8) -> u8 {
    if end <= 55 {
        (start..end).fuse().count() as u8 + 200
    } else {
        0
    }
}

/// `unwrap_or` answers the payload when the addition worked and 7 when it did not;
/// both are values, and `+ 100` is bounded by 140 + 100.
pub fn unwrapped_or(x: u8) -> u8 {
    if x <= 100 {
        x.checked_add(40).unwrap_or(7) + 100
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Two levels of merged returns.
//
// `nested` hands over a merge built out of `pick`'s merge, so the definition that
// says what `nested` returns *mentions* the symbol whose definition says what
// `pick` returned. A caller that is proven from the outer definition alone would
// be reading a disjunction whose arm names an unexplained symbol — so this case
// pins that a definition's own mentions are followed, which is the one thing a
// "assert only what the query can reach" filter must not get wrong.

fn pick(a: u8, b: u8) -> u8 {
    if a > b { a } else { b }
}

fn nested(x: u8) -> u8 {
    if x > 100 {
        0
    } else {
        pick(x, 3) + 7
    }
}

/// Proven only while the transitive definitions are kept: `pick(x, 3)` is at most
/// `x`, so `nested` is at most 107 and `+ 100` cannot overflow.
pub fn nested_caller(x: u8) -> u8 {
    if x <= 100 {
        nested(x) + 100
    } else {
        0
    }
}

/// `map_err` cannot change the variant and does not touch the success payload, so
/// the `Ok` arm only ever holds `x <= 200`.
pub fn mapped_err(x: u8) -> u8 {
    if x > 200 {
        return 0;
    }
    let value: Result<u8, u8> = Ok(x);
    match value.map_err(|e| e) {
        Ok(v) => v + 10,
        Err(e) => e,
    }
}
