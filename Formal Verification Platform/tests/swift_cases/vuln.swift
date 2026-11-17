func vulnForceUnwrap() -> Int {
    let x: Int? = nil
    return x!
}

func vulnDiv(_ a: Int) -> Int {
    let d = 0
    return a / d
}

func vulnOob() -> Int {
    let arr = [1, 2, 3]
    return arr[5]
}

func vulnOverflow() -> Int {
    let x = Int.max
    return x + 1
}
