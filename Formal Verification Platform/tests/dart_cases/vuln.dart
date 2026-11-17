int vulnNull() {
  int? x = null;
  return x!;
}

int vulnDiv(int a) {
  var d = 0;
  return a ~/ d;
}

int vulnOob() {
  var arr = [1, 2, 3];
  return arr[5];
}

int vulnRange(int n) {
  var arr = [1, 2, 3];
  return arr[-1];
}
