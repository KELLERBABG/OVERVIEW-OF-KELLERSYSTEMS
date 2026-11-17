local function safe_nil(s: string?)
    if s ~= nil then
        return #s
    end
    return 0
end

local function safe_div(a: number, b: number)
    if b ~= 0 then
        return a / b
    end
    return 0
end

local function safe_arr(arr)
    local sum = 0
    for i = 1, #arr do
        sum = sum + arr[i]
    end
    return sum
end

local function safe_type(a: number): number
    local b: number = 10
    return a + b
end
