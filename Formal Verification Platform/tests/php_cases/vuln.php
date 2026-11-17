<?php

function vulnNullDeref(?object $u): string {
    return $u->name;
}

function vulnDivZero(int $n): float {
    $d = 0;
    return $n / $d;
}

function vulnOob(): int {
    $arr = [10, 20, 30];
    return $arr[5];
}

function vulnTypeError(): int {
    $s = "abc";
    return $s + 5;
}
