local function vuln_nil()
    local s = nil
    return #s
end

local function vuln_div(a)
    local d = 0
    return a / d
end

local function vuln_oob()
    local arr = {10, 20, 30}
    return arr[5]
end

local function vuln_zero_idx()
    local arr = {10, 20, 30}
    return arr[0]
end

local function vuln_type()
    local x: number = "hello"
    return x + 1
end
