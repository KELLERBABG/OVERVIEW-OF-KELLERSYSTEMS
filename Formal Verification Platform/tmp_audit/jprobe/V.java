class V {
    int earlyReturn(Node n) {
        if (n == null) {
            return 0;
        }
        return n.value;
    }
    int earlyThrow(Node n) {
        if (n == null) {
            throw new IllegalArgumentException("null");
        }
        return n.value;
    }
    int ternary(Node n) {
        return n == null ? 0 : n.value;
    }
    int require(Node n) {
        java.util.Objects.requireNonNull(n);
        return n.value;
    }
    int chained(Node n) {
        if (n == null || n.next == null) {
            return -1;
        }
        return n.next.value;
    }
    int noGuard(Node n) {
        return n.value;
    }
}
