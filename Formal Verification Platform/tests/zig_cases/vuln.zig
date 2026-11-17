pub fn vulnUnwrap() i32 {
    const x: ?i32 = null;
    return x.?;
}

pub fn vulnDiv(a: i32) i32 {
    const d: i32 = 0;
    return @divTrunc(a, d);
}

pub fn vulnOob() i32 {
    const arr = [_]i32{ 1, 2, 3 };
    return arr[5];
}

pub fn vulnOverflow() i8 {
    const x: i8 = 127;
    return x + 1;
}
