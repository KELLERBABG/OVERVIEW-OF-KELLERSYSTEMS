//! Where the length of a slice comes from, when the *caller* says it.
//!
//! A function that takes `&mut [u8]` cannot know how long the slice is: the
//! caller chose it. Every rule that would name the length from inside the body is
//! therefore a guess, and a guess that is too large proves a check the program can
//! fail. So a body like
//!
//! ```text
//! fn stamp(out: &mut [u8], v: u8) { out[0] = v; out[1] = v; }
//! ```
//!
//! used to leave both checks undecided ("cannot name the length"), no matter how
//! its callers called it.
//!
//! The number is not a guess when the crate's own call sites state it. `&mut a`
//! on an `a: [u8; 4]` is a slice of exactly four — that is the argument's type,
//! not an assumption about the caller — and if *every* call site says four, the
//! body can be checked under it. That is what `stamp`'s two writes are proved
//! with, and it is also what turns `out[4]` on the same four into the
//! counterexample it is: the assumption is a fact about the calls, so the FAIL it
//! produces is one the program's own callers guarantee.
//!
//! The refusal matters as much as the proof: `stamp_refused` is called with a
//! four and with an eight, so there is no single length, nothing is assumed, and
//! its check stays undecided — never a FAIL, because the body cannot be shown to
//! panic — instead of being proved under whichever number came first.

/// Two writes and no guard that bounds them: both are proved under the callers'
/// four.
fn stamp(out: &mut [u8], v: u8) -> u8 {
    out[0] = v;
    out[1] = v;
    v
}

/// The counterexample beside it, from the same assumed length: index 4 of a
/// four-element slice.
fn stamp_bad(out: &mut [u8], v: u8) -> u8 {
    out[4] = v;
    v
}

/// Called with four and with eight below, so no length is assumed and this stays
/// undecided rather than proved under one of them.
fn stamp_refused(out: &mut [u8], v: u8) -> u8 {
    out[0] = v;
    v
}

/// Both call sites fix four: `stamp`'s writes are inside it.
pub fn calls_stamp(v: u8) -> u8 {
    let mut a = [0u8; 4];
    let mut b = [0u8; 4];
    stamp(&mut a, v) + stamp(&mut b, v)
}

/// The same length, one index too far.
pub fn calls_stamp_bad(v: u8) -> u8 {
    let mut a = [0u8; 4];
    let mut b = [0u8; 4];
    stamp_bad(&mut a, v) + stamp_bad(&mut b, v)
}

/// Four and eight disagree, so nothing about `stamp_refused` is assumed.
pub fn calls_stamp_refused(v: u8) -> u8 {
    let mut a = [0u8; 4];
    let mut b = [0u8; 8];
    stamp_refused(&mut a, v) + stamp_refused(&mut b, v)
}

fn main() {
    println!("{}", calls_stamp(1));
    println!("{}", calls_stamp_bad(1));
    println!("{}", calls_stamp_refused(1));
}
