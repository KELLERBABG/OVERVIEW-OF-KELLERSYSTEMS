safe_na <- function(x) {
  if (!is.na(x)) {
    return(x + 1)
  } else {
    return(0)
  }
}

safe_div <- function(a, b) {
  if (b != 0) {
    return(a / b)
  } else {
    return(0)
  }
}

safe_vec <- function(v) {
  s <- 0
  for (i in seq_along(v)) {
    s <- s + v[i]
  }
  return(s)
}
