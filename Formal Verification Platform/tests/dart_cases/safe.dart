int safeNull(int? x) {
  if (x != null) {
    return x + 1;
  }
  return 0;
}

int safeDiv(int a, int b) {
  if (b != 0) {
    return a ~/ b;
  }
  return 0;
}

int safeArr(List<int> arr) {
  int sum = 0;
  for (var i = 0; i < arr.length; i++) {
    sum += arr[i];
  }
  return sum;
}
