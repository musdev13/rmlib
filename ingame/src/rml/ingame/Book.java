package rml.ingame;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/** Items and recipes of the running version, whatever they were read from. */
final class Book {
    static final class Item {
        /** "minecraft:piston", "minecraft:planks:1", or "33" and "35:14" in versions without text ids. */
        final String id;
        /** In the game's language and in English; the same where only one is known. */
        String name, english;
        /** One more name to find it by, or null. */
        String also;
        /** Not offered in the picker: technical blocks without a name. */
        boolean hidden;
        /** Describes the picture for {@link Icons}. */
        Object icon;
        final List<Recipe> made = new ArrayList<>();
        final LinkedHashSet<Item> usedIn = new LinkedHashSet<>();
        private String[] search;

        Item(String id) { this.id = name = english = id; }

        private int rank(String[] terms, String whole) {
            if (search == null) search = new String[] {low(name), low(also == null ? english : english + " " + also), id.toLowerCase(Locale.ROOT)};
            for (String t : terms) if (!search[0].contains(t) && !search[1].contains(t) && !search[2].contains(t)) return -1;
            int best = 4;
            for (int i = 0; i < 3; i++) {
                String s = i == 2 ? search[2].substring(search[2].startsWith("minecraft:") ? 10 : 0) : search[i];
                int r = s.equals(whole) ? 0 : s.startsWith(whole) ? 1 : s.contains(" " + whole) ? 2 : s.contains(whole) ? 3 : 4;
                best = Math.min(best, r);
            }
            return best;
        }
    }

    static final class Recipe {
        /** crafting, shapeless, smelting, blasting, smoking, campfire_cooking, stonecutting, smithing */
        final String kind;
        int w, h, count = 1;
        /** Not among the game's own files: a data pack, a mod or the server added or changed it. */
        boolean added;
        /** Row by row; each cell lists what may lie there, or is null when empty. */
        Item[][] cells;
        /** The tag a cell was written as, or null. */
        String[] tags;
        Item result;

        Recipe(String kind, int w, int h) {
            this.kind = kind;
            this.w = w;
            this.h = h;
            cells = new Item[w * h][];
            tags = new String[w * h];
        }
    }

    static final String[] KINDS = {"crafting", "shapeless", "smelting", "blasting", "smoking", "campfire_cooking", "stonecutting", "smithing"};

    final Map<String, Item> items = new HashMap<>();
    final List<Recipe> recipes = new ArrayList<>();
    /** Said under the book where it may lack or differ from what the world has; null if nothing is to be said. */
    String noteEn, noteRu;
    /** Recipes that exist but have no fixed ingredients and result, such as dyeing or repairing. */
    int skipped;
    private List<Item> craftable, all;

    static String low(String s) { return s.toLowerCase(Locale.ROOT).replace('ё', 'е'); }

    Item item(String id) { return items.computeIfAbsent(id, Item::new); }

    /** Adds a recipe; one that lacks a result or has an ingredient nothing matches is counted as skipped. */
    void add(Recipe r) {
        boolean any = false, broken = r.result == null;
        for (Item[] c : r.cells) {
            any |= c != null;
            broken |= c != null && c.length == 0;
        }
        if (!any || broken) {
            skipped++;
            return;
        }
        recipes.add(r);
    }

    /** Builds the indexes; call once after names are known. */
    void finish() {
        Collections.sort(recipes, (a, b) -> kind(a) - kind(b));
        for (Recipe r : recipes) {
            r.result.made.add(r);
            for (Item[] c : r.cells) if (c != null) for (Item i : c) if (i != r.result) i.usedIn.add(r.result);
        }
        craftable = new ArrayList<>();
        all = new ArrayList<>();
        for (Item i : items.values()) if (!i.made.isEmpty()) craftable.add(i);
        for (Item i : items.values()) if (!i.hidden) all.add(i);
        for (List<Item> l : java.util.Arrays.asList(craftable, all)) Collections.sort(l, (a, b) -> {
            int c = low(a.name).compareTo(low(b.name));
            return c != 0 ? c : natural(a.id, b.id);
        });
    }

    private static int kind(Recipe r) { return java.util.Arrays.asList(KINDS).indexOf(r.kind); }

    private static int natural(String a, String b) { return a.length() != b.length() ? a.length() - b.length() : a.compareTo(b); }

    /** Craftable items that contain every word of the query in a name or the id; the best matches first. */
    List<Item> search(String query) { return search(craftable, query); }

    /** The same among all items that have a name. */
    List<Item> searchAll(String query) { return search(all, query); }

    private static List<Item> search(List<Item> among, String query) {
        final String whole = low(query.trim());
        if (whole.isEmpty()) return among;
        String[] terms = whole.split("\\s+");
        List<List<Item>> by = new ArrayList<>();
        for (int i = 0; i < 5; i++) by.add(new ArrayList<>());
        for (Item i : among) {
            int r = i.rank(terms, whole);
            if (r >= 0) by.get(r).add(i);
        }
        List<Item> out = new ArrayList<>();
        for (List<Item> l : by) out.addAll(l);
        return out;
    }
}
