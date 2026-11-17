fun safeNullHandling(s: String?): Int {
    return s?.length ?: 0
}

fun safeRequire(s: String?): Int {
    val safeS = requireNotNull(s)
    return safeS.length
}

fun safeLoop(arr: IntArray): Int {
    val a = intArrayOf(1, 2, 3)
    var sum = 0
    for (i in 0 until a.size) {
        sum += a[i]
    }
    return sum
}

fun safeCastAndDiv(x: Any, d: Int): Int {
    val str = if (x is String) x as? String else null
    val divResult = if (d != 0) 100 / d else 0
    return divResult
}
