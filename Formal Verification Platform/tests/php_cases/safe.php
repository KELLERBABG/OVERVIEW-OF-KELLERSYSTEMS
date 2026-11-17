<?php

function safeNullHandling(?string $s): int {
    if ($s === null) return 0;
    return strlen($s);
}

function safeDiv(int $a, int $b): float {
    if ($b !== 0) {
        return $a / $b;
    }
    return 0.0;
}

function safeLoop(): int {
    $arr = [10, 20, 30];
    $sum = 0;
    for ($i = 0; $i < count($arr); $i++) {
        $sum += $arr[$i];
    }
    return $sum;
}

function safeTypeCheck(mixed $v): int {
    if (is_int($v)) {
        return $v + 1;
    }
    return 0;
}
