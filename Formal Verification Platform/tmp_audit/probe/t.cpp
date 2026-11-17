const int MOD = 1000000007;
#define SPAN 16
#define ZERO_DIVISOR 0

int by_cast_of_constant(int x) {
    return static_cast<double>(x) / static_cast<double>(RAND_MAX);
}
int by_const(int x) {
    return x % MOD;
}
int by_define(int x) {
    return x % SPAN;
}
int by_zero_define(int x) {
    return x % ZERO_DIVISOR;
}
int by_param(int x, int d) {
    return x / static_cast<double>(d);
}
int shadowed(int MOD) {
    return 42 % MOD;
}
int guarded_loop(unsigned long n) {
    unsigned long count = 0;
    for (unsigned long i = 5; n / i >= 1; i *= 5) {
        count += static_cast<unsigned long>(n) / i;
    }
    return count;
}
int unguarded(int n, int d) {
    return n / d;
}
