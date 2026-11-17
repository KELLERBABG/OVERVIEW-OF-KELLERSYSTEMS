class Node { int value; Node next; }
class U {
    private final Node head = new Node();
    private Node tail;
    private static final int MOD = 1000000007;
    U() { tail = new Node(); }
    int viaInit() { return head.value; }
    int viaCtor() { return tail.value; }
    int mod(int x) { return x % MOD; }
    int loc(int x) {
        Node n = new Node();
        return n.value + x;
    }
    int own(int x) { return x / this.loc(2); }
}
