class T {
    void classic(int[] a) {
        for (int i = 0; i < a.length; i++) {
            a[i] = 1;
        }
    }
    void constant() {
        int[] b = new int[5];
        for (int i = 0; i < b.length; i++) {
            b[i] = 2;
        }
    }
    void startAt(int[] c, int from) {
        for (int i = from; i < c.length; i++) {
            c[i] = 3;
        }
    }
    void bug(int[] d) {
        for (int i = 0; i <= d.length; i++) {
            d[i] = 4;
        }
    }
    void divConst(int x) {
        final int MOD = 1000000007;
        x = x % MOD;
    }
}
