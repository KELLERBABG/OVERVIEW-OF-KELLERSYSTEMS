class Consts { static final int MOD = 1000000007; static final int N = 8; }
class Node { int value; Node next; }
class Cat {
    static final int MOD = 1000000007;

    // 1 Konstanten
    int constLocal(int x) { final int M = 97; return x % M; }
    int constField(int x) { return x % MOD; }
    int constOther(int x) { return x % Consts.MOD; }
    int constArraySize() { int[] a = new int[Consts.N]; return a[Consts.N - 1]; }
    int constMax(int x) { return x % Integer.MAX_VALUE; }

    // 2 Feldzustand
    private Node head = new Node();
    private Node tail;
    Cat() { tail = new Node(); }
    int fieldInit() { return head.value; }
    int fieldCtor() { return tail.value; }

    // 4 Guards
    int guardReturn(Node n) { if (n == null) { return 0; } return n.value; }
    int guardThrow(Node n) { if (n == null) { throw new IllegalStateException(); } return n.value; }
    int guardTernary(Node n) { return n == null ? 0 : n.value; }
    int guardOr(Node n) { if (n == null || n.next == null) { return -1; } return n.next.value; }
    int guardAnd(Node n) { if (n != null && n.next != null) { return n.next.value; } return -1; }

    // 5 Größe/Kapazität
    int sizedCopy(int n, int[] src) {
        int[] b = new int[n];
        for (int i = 0; i < n; i++) { b[i] = src[i]; }
        return b[n - 1];
    }
    int fixedLen(int[] a) {
        int[] c = new int[4];
        for (int i = 0; i < c.length; i++) { c[i] = a.length; }
        return c[3];
    }
    int lenDivisor(int[] a, int x) { return x / a.length; }

    // 6 Reset nach Zuweisung
    int resetLen(int[] a) {
        int[] d = new int[2];
        d = new int[5];
        return d[4];
    }
    int staleNull(Node n) {
        Node p = new Node();
        p = n;
        return p.value;
    }
}
