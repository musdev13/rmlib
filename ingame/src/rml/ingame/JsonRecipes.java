package rml.ingame;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Recipe files of 1.12 and later. The formats differ in where files lie, in ids ("item" + "data", "item", "id" or a bare
 * string) and in tags ({"tag": x} or "#x"); all of them are accepted everywhere, so no version check is needed.
 */
final class JsonRecipes {
    interface Files {
        /** Paths of all .json files below a folder. */
        List<String> list(String folder) throws IOException;
        /** The text, or null if there is no such file. */
        String read(String path) throws IOException;
    }

    static final String[] FOLDERS = {"data/minecraft/recipe/", "data/minecraft/recipes/", "assets/minecraft/recipes/"};
    private static final String[] TAGS = {"tags/item/", "tags/items/"};

    private final Files files;
    private final Book book;
    private final Map<String, Set<String>> tags = new HashMap<>();
    private String lastTag;

    private JsonRecipes(Files files, Book book) {
        this.files = files;
        this.book = book;
    }

    /** Returns false if this version has no recipe files. */
    static boolean read(Files files, Book book) throws IOException {
        JsonRecipes r = new JsonRecipes(files, book);
        for (String folder : FOLDERS) {
            List<String> paths = files.list(folder);
            if (paths.isEmpty()) continue;
            int bad = 0;
            for (String p : paths) {
                if (p.substring(p.lastIndexOf('/') + 1).startsWith("_")) continue;
                try {
                    r.recipe(Json.parse(files.read(p)));
                } catch (RuntimeException e) {
                    if (bad++ == 0) Hooks.debug("cannot read " + p + ": " + e);
                }
            }
            if (bad > paths.size() / 2) throw new IOException(bad + " of " + paths.size() + " recipe files have an unknown format");
            book.skipped += bad;
            return true;
        }
        return false;
    }

    /** Reads recipes written as the files are, into {@code book}. */
    static void parse(Files files, Book book, List<Object> recipes) throws IOException {
        JsonRecipes r = new JsonRecipes(files, book);
        for (Object o : recipes) {
            try {
                r.recipe(o);
            } catch (RuntimeException e) {
                book.skipped++;
            }
        }
    }

    private void recipe(Object o) throws IOException {
        String type = Json.str(Json.get(o, "type"));
        type = type == null ? "" : type.substring(type.indexOf(':') + 1);
        Book.Recipe r;
        switch (type) {
            case "crafting_shaped": r = shaped(o); break;
            case "crafting_shapeless": r = loose("shapeless", Json.list(Json.get(o, "ingredients")).toArray()); break;
            case "crafting_transmute": r = loose("shapeless", Json.get(o, "input"), Json.get(o, "material")); break;
            case "crafting_decorated_pot":
                if (Json.get(o, "back") == null) { book.skipped++; return; }
                r = new Book.Recipe("crafting", 3, 3);
                put(r, 1, Json.get(o, "back"));
                put(r, 3, Json.get(o, "left"));
                put(r, 5, Json.get(o, "right"));
                put(r, 7, Json.get(o, "front"));
                break;
            case "smelting": case "blasting": case "smoking": case "campfire_cooking": case "stonecutting":
                r = loose(type, Json.get(o, "ingredient"));
                break;
            case "smithing": r = loose("smithing", Json.get(o, "base"), Json.get(o, "addition")); break;
            case "smithing_transform": r = loose("smithing", Json.get(o, "template"), Json.get(o, "base"), Json.get(o, "addition")); break;
            default: book.skipped++; return;
        }
        Object result = Json.get(o, "result");
        String id = one(result);
        r.result = id == null ? null : book.item(id);
        r.count = (int) Json.num(Json.get(result, "count"), Json.num(Json.get(o, "count"), 1));
        book.add(r);
    }

    private Book.Recipe shaped(Object o) throws IOException {
        List<Object> rows = Json.list(Json.get(o, "pattern"));
        int w = 0;
        for (Object row : rows) w = Math.max(w, ((String) row).length());
        Book.Recipe r = new Book.Recipe("crafting", w, rows.size());
        for (int y = 0; y < r.h; y++) {
            String row = (String) rows.get(y);
            for (int x = 0; x < row.length(); x++) {
                if (row.charAt(x) != ' ') put(r, y * w + x, Json.get(Json.get(o, "key"), row.substring(x, x + 1)));
            }
        }
        return r;
    }

    private Book.Recipe loose(String kind, Object... parts) throws IOException {
        int n = 0;
        for (Object p : parts) if (p != null) n++;
        int w = kind.equals("smithing") ? n : n <= 1 ? n : n <= 4 ? 2 : 3;
        Book.Recipe r = new Book.Recipe(kind, w, w == 0 ? 0 : (n + w - 1) / w);
        int at = 0;
        for (Object p : parts) if (p != null) put(r, at++, p);
        return r;
    }

    private void put(Book.Recipe r, int at, Object ingredient) throws IOException {
        Set<String> ids = new LinkedHashSet<>();
        lastTag = null;
        ingredient(ingredient, ids);
        Book.Item[] c = new Book.Item[ids.size()];
        int i = 0;
        for (String id : ids) c[i++] = book.item(id);
        r.cells[at] = c;
        r.tags[at] = lastTag;
    }

    private void ingredient(Object o, Set<String> out) throws IOException {
        List<Object> l = Json.list(o);
        if (l != null) {
            for (Object e : l) ingredient(e, out);
            if (l.size() > 1) lastTag = null;
            return;
        }
        String tag = Json.str(Json.get(o, "tag")), id = one(o);
        if (tag == null && id != null && id.startsWith("#")) tag = id.substring(1);
        if (tag != null) {
            tag = full(tag);
            out.addAll(tag(tag));
            lastTag = "#" + tag;
        } else if (id != null) {
            out.add(id);
        }
    }

    /** The id in a string or in an object with "id" or "item"; metadata of 1.12 is appended. */
    private static String one(Object o) {
        String id = Json.str(o);
        if (id == null) id = Json.str(Json.get(o, "id"));
        if (id == null) id = Json.str(Json.get(o, "item"));
        if (id == null) return null;
        if (id.startsWith("#")) return id;
        int data = (int) Json.num(Json.get(o, "data"), 0);
        return full(id) + (data == 0 || data == 32767 ? "" : ":" + data);
    }

    private static String full(String id) { return id.indexOf(':') < 0 ? "minecraft:" + id : id; }

    private Set<String> tag(String name) throws IOException {
        Set<String> out = tags.get(name);
        if (out != null) return out;
        // Stored first, so that a tag that contains itself ends.
        tags.put(name, out = new LinkedHashSet<>());
        int c = name.indexOf(':');
        String text = null;
        for (String t : TAGS) if (text == null) text = files.read("data/" + name.substring(0, c) + "/" + t + name.substring(c + 1) + ".json");
        if (text == null) return out;
        List<Object> values = Json.list(Json.get(Json.parse(text), "values"));
        for (Object v : new ArrayList<>(values)) {
            String id = one(v);
            if (id == null) continue;
            if (id.startsWith("#")) out.addAll(tag(full(id.substring(1))));
            else out.add(id);
        }
        return out;
    }
}
