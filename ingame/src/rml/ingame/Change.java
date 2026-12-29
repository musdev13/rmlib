package rml.ingame;

import java.util.ArrayDeque;
import java.util.Map;
import java.util.Objects;

/**
 * A write of one or several slots that happens only if they still hold what was seen: all of them or none. Data is as
 * {@link GameState#get} gives it; null is an empty slot.
 */
final class Change {
    final int[] slots;
    final Map<String, Object>[] expect, want;
    /** What the slots hold afterwards, as the game reads it. */
    final Map<String, Object>[] after;
    /** Set last, by the thread that did the work. */
    volatile boolean done;
    volatile ItemData.Problem problem;

    @SuppressWarnings("unchecked")
    Change(int[] slots, Map<String, Object>[] expect, Map<String, Object>[] want) {
        this.slots = slots;
        this.expect = expect;
        this.want = want;
        after = (Map<String, Object>[]) new Map<?, ?>[slots.length];
    }

    @SuppressWarnings("unchecked")
    static Change one(int slot, Map<String, Object> expect, Map<String, Object> want) {
        return new Change(new int[] {slot}, (Map<String, Object>[]) new Map<?, ?>[] {expect}, (Map<String, Object>[]) new Map<?, ?>[] {want});
    }

    @SuppressWarnings("unchecked")
    static Change swap(int a, Map<String, Object> at, int b, Map<String, Object> bt) {
        return new Change(new int[] {a, b}, (Map<String, Object>[]) new Map<?, ?>[] {at, bt}, (Map<String, Object>[]) new Map<?, ?>[] {bt, at});
    }

    /** The stacks of one player. */
    interface Stacks {
        Object raw(int slot) throws Exception;
        Map<String, Object> read(Object stack) throws Exception;
        /** A new stack, or the game's empty one for null. */
        Object make(Map<String, Object> data) throws Exception;
        void put(int slot, Object stack) throws Exception;
    }

    static ItemData.Problem changed() { return new ItemData.Problem("The slot has changed since: nothing was touched", "Слот уже изменился: ничего не тронуто"); }

    /** Call on the thread that owns the inventory. */
    void apply(Stacks s) throws Exception {
        int n = slots.length;
        Object[] old = new Object[n], next = new Object[n];
        for (int i = 0; i < n; i++) {
            old[i] = s.raw(slots[i]);
            if (!Objects.equals(s.read(old[i]), expect[i])) throw changed();
        }
        // Everything is made before anything is written. A stack that only moves keeps its object.
        boolean[] used = new boolean[n];
        for (int i = 0; i < n; i++) {
            for (int j = 0; j < n && next[i] == null && want[i] != null; j++) {
                if (used[j] || j == i || !want[i].equals(expect[j])) continue;
                used[j] = true;
                next[i] = old[j];
            }
            if (next[i] == null) next[i] = s.make(want[i]);
        }
        Map<?, ?>[] made = new Map<?, ?>[n];
        for (int i = 0; i < n; i++) {
            made[i] = s.read(next[i]);
            if ((made[i] == null) != (want[i] == null)) throw failed();
        }
        boolean ok = false;
        try {
            for (int i = 0; i < n; i++) s.put(slots[i], next[i]);
            for (int i = 0; i < n; i++) {
                after[i] = s.read(s.raw(slots[i]));
                if (!Objects.equals(after[i], made[i])) throw failed();
            }
            ok = true;
        } finally {
            if (!ok) for (int i = 0; i < n; i++) s.put(slots[i], old[i]);
        }
    }

    private static ItemData.Problem failed() { return new ItemData.Problem("The game did not take the change; the slots are as before", "Игра не приняла изменение; слоты остались как были"); }

    /** What was done in one world, so that it can be taken back. */
    static final class History {
        private static final class Done {
            final Change change;
            boolean blocked;

            Done(Change c) { change = c; }
        }

        private final ArrayDeque<Done> done = new ArrayDeque<>();
        private Object world;

        /** Another world has other inventories: nothing done in the last one may be taken back in it. */
        void in(Object now) {
            if (now == world) return;
            world = now;
            done.clear();
        }

        boolean empty() { return done.isEmpty(); }

        void add(Change c) {
            done.push(new Done(c));
            while (done.size() > 100) done.removeLast();
        }

        /** The write that takes the newest one back; it refuses if a slot has changed since. */
        Change undo() {
            Change c = done.peek() == null ? null : done.peek().change;
            return c == null ? null : new Change(c.slots, c.after, c.expect);
        }

        void undone() { done.poll(); }

        /** The newest one could not be taken back. @return whether it is given up, on the second try */
        boolean refused() {
            Done d = done.peek();
            if (d == null) return false;
            if (d.blocked) {
                done.poll();
                return true;
            }
            d.blocked = true;
            return false;
        }
    }
}
