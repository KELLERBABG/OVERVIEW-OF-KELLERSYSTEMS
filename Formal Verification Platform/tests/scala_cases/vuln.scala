object Vuln {
  def vulnOption(): Int = {
    val x: Option[Int] = None
    x.get
  }
  def vulnHead(): Int = {
    val xs: List[Int] = List.empty
    xs.head
  }
  def vulnDiv(a: Int): Int = {
    val d = 0
    a / d
  }
  def vulnOob(): Int = {
    val arr = Array(1, 2, 3)
    arr(5)
  }
}
