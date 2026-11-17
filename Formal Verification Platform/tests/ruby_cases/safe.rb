def safe_len(s)
  return 0 if s.nil?
  s.length
end

def safe_div(a, b)
  return 0 if b == 0
  a / b
end

def safe_arr(arr)
  sum = 0
  for i in 0...arr.length
    sum += arr[i]
  end
  sum
end
