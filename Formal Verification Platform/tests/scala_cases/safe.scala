object Safe {
  def safeHead(xs: List[Int]): Int = if (xs.nonEmpty) xs.head else 0
  def safeOption(x: Option[Int]): Int = x.getOrElse(0)
  def safeDiv(a: Int, b: Int): Int = if (b != 0) a / b else 0
  def safeArr(arr: Array[Int]): Int = {
    var sum = 0
    for (i <- 0 until arr.length) { sum += arr(i) }
    sum
  }
}
