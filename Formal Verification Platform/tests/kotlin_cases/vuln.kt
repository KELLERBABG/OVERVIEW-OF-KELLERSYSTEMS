fun vulnNpe(s: String?): Int {
    return s!!.length
}

fun vulnDivZero(): Int {
    val d = 0
    return 10 / d
}

fun vulnArrayOob(): Int {
    val a = intArrayOf(1, 2, 3)
    return a[5]
}

fun vulnCast(x: Any): String {
    return x as String
}
