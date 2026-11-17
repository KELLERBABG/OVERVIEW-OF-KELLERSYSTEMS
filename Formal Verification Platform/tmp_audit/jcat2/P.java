class P {
    private int[] data;
    private int n;
    P(int n) { this.n = n; this.data = new int[n]; }
    int fieldLen() {
        int s = 0;
        for (int i = 0; i < n; i++) { s += data[i]; }
        return s;
    }
    int fieldLenViaThis() {
        int s = 0;
        for (int i = 0; i < this.n; i++) { s += this.data[i]; }
        return s;
    }
    int ctorArray(int[] src) {
        int[] local = new int[src.length];
        for (int i = 0; i < src.length; i++) { local[i] = src[i]; }
        return local[src.length - 1];
    }
    int guardIf(int[] a, int i) {
        if (i >= 0 && i < a.length) { return a[i]; }
        return 0;
    }
    int guardLenLeft(int[] a, int i) {
        if (a.length > i) { return a[i]; }
        return 0;
    }
    int last(int[] a) { return a[a.length - 1]; }
    int reverse(int[] a) {
        int s = 0;
        for (int i = a.length - 1; i >= 0; i--) { s += a[i]; }
        return s;
    }
    int each(int[] a) {
        int s = 0;
        for (int v : a) { s += v; }
        return s;
    }
    int sizeLoop(java.util.List<Integer> l) {
        int s = 0;
        for (int i = 0; i < l.size(); i++) { s += l.get(i); }
        return s;
    }
}
