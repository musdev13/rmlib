package rml.ingame;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.IntPredicate;

/** A saved set of stacks, and where they go when it is given back: only ever into empty slots. */
final class Kits {
    static final class Plan {
        final List<Integer> slots = new ArrayList<>();
        final List<Map<String, Object>> items = new ArrayList<>(), unfit = new ArrayList<>();
    }

    private Kits() {}

    static Map<String, Object> make(String name, ItemData.Kind kind, Map<String, Object>[] inventory, IntPredicate chosen) {
        List<Object> l = new ArrayList<>();
        for (int i = 0; i < inventory.length; i++) if (inventory[i] != null && chosen.test(i)) l.add(Banner.map("slot", new Snbt.Num(i, 'i'), "item", inventory[i]));
        return Banner.map("name", name, "kind", kind.name(), "items", l);
    }

    /** The stacks of a kit by slot. */
    @SuppressWarnings("unchecked")
    static Map<String, Object>[] slots(Map<String, Object> kit) {
        Map<String, Object>[] s = (Map<String, Object>[]) new Map<?, ?>[Slots.COUNT];
        List<Object> l = Json.list(kit.get("items"));
        if (l != null) for (Object o : l) {
            Object at = Json.get(o, "slot"), item = Json.get(o, "item");
            if (!(at instanceof Snbt.Num) || Json.map(item) == null) continue;
            int i = (int) ((Snbt.Num) at).whole();
            if (i >= 0 && i < Slots.COUNT) s[i] = Json.map(item);
        }
        return s;
    }

    /**
     * Each stack goes to its own slot if that is free, else to a free one of the 36; what finds none is left over.
     * @param free whether a slot exists and is empty
     */
    static Plan plan(Map<String, Object>[] kit, IntPredicate free) {
        Plan p = new Plan();
        List<Integer> later = new ArrayList<>();
        for (int i = 0; i < kit.length; i++) {
            if (kit[i] == null) continue;
            if (free.test(i)) {
                p.slots.add(i);
                p.items.add(kit[i]);
            } else {
                later.add(i);
            }
        }
        int at = 0;
        for (int i : later) {
            while (at < Slots.ARMOUR && (p.slots.contains(at) || !free.test(at))) at++;
            if (at < Slots.ARMOUR) {
                p.slots.add(at);
                p.items.add(kit[i]);
            } else {
                p.unfit.add(kit[i]);
            }
        }
        return p;
    }
}
