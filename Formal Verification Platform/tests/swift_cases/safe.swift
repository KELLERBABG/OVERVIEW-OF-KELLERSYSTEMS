func safeForceUnwrap(_ x: Int?) -> Int {
    if let v = x {
        return v
    } else {
        return 0
    }
}

func safeDiv(_ a: Int, _ b: Int) -> Int {
    if b != 0 {
        return a / b
    } else {
        return 0
    }
}

func safeSum(_ arr: [Int]) -> Int {
    var sum = 0
    for i in 0..<arr.count {
        sum += arr[i]
    }
    return sum
}
