//! Where the length of a slice comes from, when the body itself says it.
//!
//! A bounds check is `index < len`, and two shapes of `len` used to have no
//! term at all — one because the slice was produced by a call, the other
//! because it was produced by a coercion:
//!
//! ```text
//! let b = s.as_bytes();          // the length of `b` is the length of `s`
//! b[i]                           // ... but the check read a different symbol
//!
//! let out: &mut [u8] = &mut buf; // `buf: [u8; 3]`, so this is a slice of 3
//! out[i]
//! ```
//!
//! Both are the program's own statement about the object, not an assumption:
//! `str::as_bytes` returns the receiver's bytes and cannot return a different
//! number of them, and an `Unsize` coercion of `&[T; N]` yields exactly `N`
//! elements. Naming either one is what lets a guard written over one quantity
//! decide the check written over the other — and what turns `out[5]` on a
//! three-element array into the counterexample it is, instead of a gap.
//!
//! So the two functions below are **proved** and the two after them **fail**,
//! with a witness whose length is the array's own three. Both directions are
//! here because the failure is the half that a wrong model would swallow: a
//! length guessed too large would prove `out[5]` too.

/// The length of `b` is the length of `s`, so the guard's `< 2` bounds the check.
pub fn bytes_guarded(s: &str) -> u8 {
    let b = s.as_bytes();
    if b.len() < 2 {
        return 0;
    }
    b[0] | b[1]
}

/// The same fact written the other way round: the guard is on the string.
pub fn bytes_three(s: &str) -> u8 {
    if s.len() < 3 {
        return 0;
    }
    let b = s.as_bytes();
    b[0] | b[1] | b[2]
}

/// No guard: `s` may be shorter than six bytes, so this is a real panic.
pub fn bytes_unguarded(s: &str) -> u8 {
    let b = s.as_bytes();
    b[5]
}

/// A slice of a `[u8; 3]`: indices 0 and 2 are inside it, index 5 is not.
pub fn array_coerced(n: u8) -> usize {
    let mut buf = [0u8; 3];
    let out: &mut [u8] = &mut buf;
    out[0] = n;
    out[2] = 9;
    3
}

/// The counterexample beside it, from the same coerced slice.
pub fn array_unguarded(n: u8) -> u8 {
    let mut buf = [0u8; 3];
    let out: &mut [u8] = &mut buf;
    out[5] = n;
    out[0]
}

fn main() {
    println!("{}", bytes_guarded("ab"));
    println!("{}", bytes_three("abc"));
    println!("{}", array_coerced(1));
    println!("{}", array_unguarded(1));
}
