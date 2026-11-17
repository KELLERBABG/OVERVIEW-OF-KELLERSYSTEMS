vuln_na <- function() {
  x <- NA
  return(x + 1)
}

vuln_div <- function(a) {
  d <- 0
  return(a / d)
}

vuln_oob_high <- function() {
  v <- c(10, 20, 30)
  return(v[5])
}

vuln_oob_zero <- function() {
  v <- c(10, 20, 30)
  return(v[0])
}
