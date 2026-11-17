def vuln_nil()
  s = nil
  s.length
end

def vuln_div(a)
  d = 0
  a / d
end

def vuln_oob()
  arr = [1, 2, 3]
  arr[5]
end

def vuln_type()
  x = "hello"
  x + 5
end
