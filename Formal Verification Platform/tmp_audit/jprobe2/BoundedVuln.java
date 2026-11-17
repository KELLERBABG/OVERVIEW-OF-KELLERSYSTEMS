public class BoundedVuln {
    public void boundedOobLoop(int[] arr) {
        int[] fixed = new int[5];
        for (int i = 0; i <= 5; i++) {
            fixed[i] = i;
        }
    }
}
