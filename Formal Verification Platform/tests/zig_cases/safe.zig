pub fn safeUnwrap(x: ?i32) i32 {
    if (x) |v| {
        return v;
    }
    return 0;
}

pub fn safeDiv(a: i32, b: i32) i32 {
    if (b != 0) {
        return @divTrunc(a, b);
    }
    return 0;
}

pub fn safeSlice(arr: []const i32) i32 {
    var sum: i32 = 0;
    var i: usize = 0;
    while (i < arr.len) : (i += 1) {
        sum += arr[i];
    }
    return sum;
}
