// A6: Panics whose receiver variant is statically known are decided directly:
// the safe variants leave no finding at all, and the failing variants are counterexamples.

pub fn known_none() -> u8 {
    let x: Option<u8> = None;
    x.unwrap()
}

pub fn known_err() -> u8 {
    let x: Result<u8, u8> = Err(1);
    x.unwrap()
}

pub fn known_ok_unwrap_err() -> u8 {
    let x: Result<u8, u8> = Ok(1);
    x.unwrap_err()
}

pub fn known_some() -> u8 {
    let x: Option<u8> = Some(5);
    x.unwrap()
}

pub fn known_ok() -> u8 {
    let x: Result<u8, u8> = Ok(5);
    x.unwrap()
}

pub fn known_err_unwrap_err() -> u8 {
    let x: Result<u8, u8> = Err(5);
    x.unwrap_err()
}

// The payload the model names has to be the value the call returns: `Some(5)`
// unwrapped is 5, and `arr[5]` is out of bounds for a four-element array. A
// model that returned anything else — the error field of the wrong variant, or
// a fresh symbol — would either hide this counterexample or invent one.
pub fn known_some_payload_is_out_of_bounds() -> u8 {
    let x: Option<usize> = Some(5);
    let idx = x.unwrap();
    let arr = [0u8, 1, 2, 3];
    arr[idx]
}

pub fn dead_site(flag: bool) -> u8 {
    if flag && !flag {
        let x: Option<u8> = None;
        x.unwrap()
    } else {
        0
    }
}

fn main() {
    let _ = known_some();
    let _ = known_ok();
    let _ = known_err_unwrap_err();
    let _ = unchanged_unwrap_payload();
    let _ = dead_site(false);
}

// `known_some_payload_is_out_of_bounds` is called so the counterexample is
// reachable from the crate's own entry point.
pub fn unchanged_unwrap_payload() -> u8 {
    known_some_payload_is_out_of_bounds()
}
