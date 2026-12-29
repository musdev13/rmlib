package rml.ingame;

import java.util.HashMap;
import java.util.Map;

/** Tests of the inventory section: slot numbers, writes that must not lose anything, undo, rights and commands. */
final class InventoryTest {
    private InventoryTest() {}

    static void run() throws Exception {
        numbers();
        ways();
        writes();
        commands();
        enchants();
    }

    private static void numbers() {
        int[][] w = {{0, 36}, {8, 44}, {9, 9}, {35, 35}, {36, 8}, {37, 7}, {38, 6}, {39, 5}, {40, 45}};
        for (int[] s : w) RecipeTest.same("window slot of " + s[0], s[1], Slots.window(s[0]));
        String[][] n = {{"0", "slot.hotbar.0"}, {"9", "slot.inventory.0"}, {"35", "slot.inventory.26"}, {"36", "slot.armor.feet"}, {"39", "slot.armor.head"}, {"40", "slot.weapon.offhand"}};
        for (String[] s : n) {
            RecipeTest.same("1.12 name of " + s[0], s[1], Slots.command(ItemData.Kind.MIDDLE, Integer.parseInt(s[0])));
            RecipeTest.same("modern name of " + s[0], s[1].substring(5), Slots.command(ItemData.Kind.MODERN, Integer.parseInt(s[0])));
        }
    }

    private static void ways() {
        RecipeTest.same("own world", Slots.Way.DIRECT, Slots.way(ItemData.Kind.OLD, true, false, null, false));
        RecipeTest.same("old server", Slots.Way.NONE, Slots.way(ItemData.Kind.OLD, false, false, null, false));
        RecipeTest.same("creative", Slots.Way.DIRECT, Slots.way(ItemData.Kind.MIDDLE, false, true, null, false));
        RecipeTest.same("1.12 server", Slots.Way.COMMAND, Slots.way(ItemData.Kind.MIDDLE, false, false, null, true));
        RecipeTest.same("1.5 server", Slots.Way.NONE, Slots.way(ItemData.Kind.MIDDLE, false, false, null, false));
        RecipeTest.same("modern without the command", Slots.Way.NONE, Slots.way(ItemData.Kind.MODERN, false, false, false, true));
        RecipeTest.same("modern server", Slots.Way.COMMAND, Slots.way(ItemData.Kind.MODERN, false, false, true, true));
        RecipeTest.same("one command", true, Slots.can(Slots.Way.COMMAND, 1));
        RecipeTest.same("no move by commands", false, Slots.can(Slots.Way.COMMAND, 2));
        RecipeTest.same("move in the world", true, Slots.can(Slots.Way.DIRECT, 2));
        RecipeTest.same("operator level", Boolean.TRUE, Rights.level(true));
        RecipeTest.same("no operator is unknown", null, Rights.level(false));
        RecipeTest.same("so a plugin may grant it", Rights.UNKNOWN, Rights.of(false, false, Rights.level(false), false));
    }

    /** An inventory whose stacks are wrappers, so that moving an object shows. */
    private static final class Fake implements Change.Stacks {
        final Map<Integer, Object> at = new HashMap<>();
        int failPut = -1, ignorePut = -1, puts;

        @Override public Object raw(int slot) { return at.get(slot); }

        @SuppressWarnings("unchecked")
        @Override public Map<String, Object> read(Object s) { return s == null ? null : (Map<String, Object>) ((Object[]) s)[0]; }

        @Override public Object make(Map<String, Object> data) throws Exception {
            if (data != null && data.containsKey("bad")) throw new ItemData.Problem("bad item", "");
            return data == null ? null : new Object[] {data};
        }

        @Override public void put(int slot, Object s) throws Exception {
            int n = puts++;
            if (n == failPut) throw new IllegalStateException("broken write");
            if (n != ignorePut) at.put(slot, s);
        }
    }

    private static Map<String, Object> item(String id) {
        Map<String, Object> m = new HashMap<>();
        m.put("id", id);
        return m;
    }

    private static String apply(Change c, Fake f) throws Exception {
        try {
            c.apply(f);
            return "done";
        } catch (ItemData.Problem p) {
            return p.en.startsWith("The slot has changed") ? "changed" : p.en.startsWith("The game did not") ? "failed" : p.en;
        } catch (IllegalStateException e) {
            return "threw";
        }
    }

    private static String held(Fake f) { return ItemData.id(f.read(f.at.get(0)) == null ? new HashMap<>() : f.read(f.at.get(0))) + "," + ItemData.id(f.read(f.at.get(9)) == null ? new HashMap<>() : f.read(f.at.get(9))); }

    private static void writes() throws Exception {
        Fake f = new Fake();
        Object a = f.make(item("a"));
        f.at.put(0, a);
        RecipeTest.same("move", "done", apply(Change.swap(0, item("a"), 9, null), f));
        RecipeTest.same("moved", ",a", held(f));
        RecipeTest.same("the same object", true, f.at.get(9) == a);
        RecipeTest.same("stale", "changed", apply(Change.one(9, item("x"), null), f));
        RecipeTest.same("untouched", ",a", held(f));

        for (int i = 0; i < 2; i++) {
            f.puts = 0;
            f.failPut = i;
            RecipeTest.same("a write that throws", "threw", apply(Change.swap(9, item("a"), 0, null), f));
            RecipeTest.same("restored", ",a", held(f));
            f.puts = 0;
            f.failPut = -1;
            f.ignorePut = i;
            RecipeTest.same("a write that is lost", "failed", apply(Change.swap(9, item("a"), 0, null), f));
            RecipeTest.same("restored", ",a", held(f));
            f.ignorePut = -1;
        }
        Map<String, Object> bad = item("b");
        bad.put("bad", true);
        f.puts = 0;
        RecipeTest.same("cannot be made", "bad item", apply(Change.one(9, item("a"), bad), f));
        RecipeTest.same("nothing written", 0, f.puts);

        // Undo of a delete, then of an overwrite.
        Change.History h = new Change.History();
        Object world = new Object();
        h.in(world);
        Change delete = Change.one(9, item("a"), null);
        delete.apply(f);
        h.add(delete);
        f.at.put(9, f.make(item("new")));
        RecipeTest.same("undo never overwrites", "changed", apply(h.undo(), f));
        RecipeTest.same("kept the new one", ",new", held(f));
        RecipeTest.same("first refusal keeps it", false, h.refused());
        f.at.put(9, null);
        RecipeTest.same("undo when free again", "done", apply(h.undo(), f));
        h.undone();
        RecipeTest.same("back", ",a", held(f));
        RecipeTest.same("nothing left", true, h.empty());
        h.add(delete);
        h.refused();
        RecipeTest.same("second refusal gives it up", true, h.refused());
        RecipeTest.same("given up", true, h.empty());
        h.add(delete);
        h.in(world);
        RecipeTest.same("same world", false, h.empty());
        h.in(new Object());
        RecipeTest.same("another world forgets", true, h.empty());
    }

    private static String command(ItemData.Kind k, int slot, String data, boolean item) throws Exception {
        return ItemData.command(k, k == ItemData.Kind.MODERN ? "@s" : "Bob", slot, data == null ? null : Snbt.parse(data), item);
    }

    private static void commands() throws Exception {
        String s = "{id:\"minecraft:bow\",Count:2b}";
        RecipeTest.same("modern armour", "item replace entity @s armor.head with minecraft:bow 2", command(ItemData.Kind.MODERN, 39, s, true));
        RecipeTest.same("1.13 inventory", "replaceitem entity @s inventory.0 minecraft:bow 2", command(ItemData.Kind.MODERN, 9, s, false));
        RecipeTest.same("1.12 other hand", "replaceitem entity Bob slot.weapon.offhand minecraft:bow 2 0", command(ItemData.Kind.MIDDLE, 40, s, true));
        RecipeTest.same("modern delete", "item replace entity @s hotbar.3 with air", command(ItemData.Kind.MODERN, 3, null, true));
        RecipeTest.same("1.13 delete", "replaceitem entity @s hotbar.3 air", command(ItemData.Kind.MODERN, 3, null, false));
        RecipeTest.same("1.12 delete", "replaceitem entity Bob slot.inventory.26 minecraft:air", command(ItemData.Kind.MIDDLE, 35, null, true));
    }

    private static void enchants() throws Exception {
        Map<String, Object> lang = new HashMap<>();
        lang.put("enchantment.minecraft.sharpness", "Sharpness");
        lang.put("enchantment.minecraft.sharpness.desc", "x");
        lang.put("enchantment.level.1", "I");
        lang.put("enchantment.mod.zap", "Zap");
        RecipeTest.same("modern list", "{sharpness=Sharpness, mod:zap=Zap}", Enchants.list(ItemData.Kind.MODERN, lang).toString());
        Map<String, Object> old = new HashMap<>();
        old.put("enchantment.damage.all", "Острота");
        RecipeTest.same("1.12 list", "{sharpness=Острота}", Enchants.list(ItemData.Kind.MIDDLE, old).toString());

        Map<String, Object> m = Snbt.parse("{id:\"minecraft:bow\",Count:1b}");
        Map<String, Integer> c = new java.util.LinkedHashMap<>();
        c.put("sharpness", 1000);
        c.put("mod:zap", 2);
        Enchants.set(ItemData.Kind.MODERN, m, c);
        RecipeTest.same("levels are cut to what is read", "{sharpness=255, mod:zap=2}", Enchants.of(ItemData.Kind.MODERN, m).toString());

        String full = "{id:\"minecraft:bow\",Count:1b,tag:{display:{Name:\"n\"},Enchantments:[{id:\"minecraft:power\",lvl:1s}],Other:1}}";
        Map<String, Object> a = Snbt.parse(full), b = Snbt.parse(full), k = Snbt.parse(full);
        ItemData.changed(ItemData.Kind.MODERN, a, "minecraft:stick", false);
        RecipeTest.same("another type drops them", "{id:\"minecraft:stick\",Count:1b,tag:{Other:1}}", Snbt.line(a));
        ItemData.changed(ItemData.Kind.MODERN, b, "minecraft:stick", true);
        RecipeTest.same("unless kept", true, Snbt.parse(full.replace("bow", "stick")).equals(b));
        ItemData.changed(ItemData.Kind.MODERN, k, "minecraft:enchanted_book", true);
        RecipeTest.same("a book stores them", "{power=1}", Enchants.of(ItemData.Kind.MODERN, k).toString());
    }
}
