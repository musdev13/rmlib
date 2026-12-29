package rml.ingame;

import java.io.IOException;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.TreeSet;

/**
 * The recipes the running world really has, from 1.12 on: those of the game's files, plus what data packs, mods and the
 * server added. They are looked for in the integrated server, on a server in the connection, in 1.12 in a static
 * registry. Where the game has a codec for recipes it writes them as the files are written; before, they are read by
 * their fields. If they are not found the book stays as the files have it.
 */
final class LiveRecipes {
    private LiveRecipes() {}

    /** Whether the player is now in another world or server than the book was read in. */
    static boolean moved(Recipes.Game game, Object from) {
        try {
            final Adapter a = Adapter.find();
            Object now = game.run(() -> a.inWorld() ? a.recipeRoot() : null);
            return now != null && now != from;
        } catch (Exception e) {
            return false;
        }
    }

    /** Replaces the book's recipes by the live ones, marked where they differ. @return what they were read from, or null */
    static Object merge(Recipes.Game game, JsonRecipes.Files files, Book book) {
        try {
            int v = Version.running();
            if (v >= 0 && v < Version.of(1, 12, 0)) return null;
            final Adapter a = Adapter.find();
            final boolean[] local = new boolean[1];
            final Object[] root = new Object[1];
            if (!game.run(() -> {
                if (!a.inWorld()) return false;
                local[0] = a.local();
                root[0] = a.recipeRoot();
                return true;
            })) return null;
            List<Object> found = game.run(() -> find(a, root[0]));
            if (found == null) {
                if (!local[0] && v >= Version.of(1, 21, 2)) {
                    book.noteEn = "this server sends no recipes: the game's own";
                    book.noteRu = "сервер не присылает рецепты: только из игры";
                }
                Hooks.debug("recipes: no live recipes found");
                return root[0];
            }
            Book live = new Book();
            Class<?> type = codecType(found.get(0));
            if (type != null) encoded(game, a, files, live, root[0], type, found);
            else plain(game, a, live, found);
            if (live.recipes.size() * 2 < book.recipes.size()) {
                Hooks.debug("recipes: only " + live.recipes.size() + " live recipes understood of " + found.size());
                return root[0];
            }
            Map<String, ArrayDeque<Book.Recipe>> own = new HashMap<>();
            for (Book.Recipe r : book.recipes) own.computeIfAbsent(key(r), k -> new ArrayDeque<>()).add(r);
            List<Book.Recipe> all = new ArrayList<>();
            int added = 0;
            for (Book.Recipe r : live.recipes) {
                ArrayDeque<Book.Recipe> same = own.get(key(r));
                if (same != null && !same.isEmpty()) {
                    all.add(same.poll());
                    continue;
                }
                Book.Recipe n = new Book.Recipe(r.kind, r.w, r.h);
                n.count = r.count;
                n.tags = r.tags;
                n.added = true;
                n.result = book.item(r.result.id);
                for (int i = 0; i < r.cells.length; i++) if (r.cells[i] != null) {
                    n.cells[i] = new Book.Item[r.cells[i].length];
                    for (int j = 0; j < r.cells[i].length; j++) n.cells[i][j] = book.item(r.cells[i][j].id);
                }
                all.add(n);
                added++;
            }
            book.recipes.clear();
            book.recipes.addAll(all);
            Hooks.debug("recipes: " + all.size() + " live, " + added + " not in the game's files");
            return root[0];
        } catch (Exception e) {
            Hooks.debug("recipes: the live ones could not be read: " + e);
            return null;
        }
    }

    private static String key(Book.Recipe r) {
        List<String> cells = new ArrayList<>();
        for (Book.Item[] c : r.cells) {
            if (c == null) continue;
            Set<String> ids = new TreeSet<>();
            for (Book.Item i : c) ids.add(i.id);
            cells.add(ids.toString());
        }
        Collections.sort(cells);
        return r.result.id + "*" + r.count + cells;
    }

    // Finding

    /** The recipes: the first large map or collection, breadth first, whose elements are or wrap recipes. */
    private static List<Object> find(Adapter a, Object root) throws Exception {
        ArrayDeque<Object[]> queue = new ArrayDeque<>();
        Map<Object, Boolean> seen = new IdentityHashMap<>();
        if (root != null) queue.add(new Object[] {root, 0});
        // 1.12 keeps them in a static registry.
        if (Version.running() < Version.of(1, 13, 0)) {
            for (Class<?> c : Live.inst.getAllLoadedClasses()) {
                if (!Live.named(c) || c.getClassLoader() != a.stack.getClassLoader()) continue;
                try {
                    for (Field f : c.getDeclaredFields()) {
                        if (!Modifier.isStatic(f.getModifiers()) || !Live.isGame(f.getType()) || !Iterable.class.isAssignableFrom(f.getType())) continue;
                        f.setAccessible(true);
                        Object v = f.get(null);
                        if (v != null) queue.add(new Object[] {v, 0});
                    }
                } catch (LinkageError | ReflectiveOperationException e) {
                    // A class that cannot be used.
                }
            }
        }
        while (!queue.isEmpty() && seen.size() < 20000) {
            Object[] next = queue.poll();
            Object o = next[0];
            int depth = (Integer) next[1];
            if (seen.put(o, true) != null) continue;
            if (o instanceof java.nio.file.Path) continue;
            Iterable<?> elements = o instanceof Map ? ((Map<?, ?>) o).values() : o instanceof Iterable ? (Iterable<?>) o : null;
            if (elements != null) try {
                List<Object> found = new ArrayList<>();
                int n = 0;
                for (Object e : flat(elements)) {
                    Object r = recipe(a, e);
                    if (r != null) found.add(r);
                    else if (depth < 6 && e != null && n < 16) queue.add(new Object[] {e, depth + 1});
                    if (++n > 64 && found.isEmpty()) break;
                }
                if (found.size() >= 50) {
                    // Since 1.20.2 recipes declare their codec; other things that do have no result.
                    int made = 0;
                    boolean coded = true;
                    for (Object r : found) {
                        coded &= codecType(r) != null;
                        if (result(a, r)) made++;
                    }
                    Hooks.debug("recipes: " + found.size() + " of " + found.get(0).getClass().getName() + ", " + made + " with a result, coded " + coded);
                    // Before, the smallest set of recipes (1.12) is over 400 and smaller lists of things with results exist.
                    if (Version.running() < Version.of(1, 20, 2) ? found.size() >= 250 : coded && made >= 20) return found;
                }
            } catch (UnsupportedOperationException | java.util.ConcurrentModificationException e) {
                // A collection that cannot be gone through, or one the server is changing.
            }
            // The game's own classes only: not the JDK's or a library's.
            if (depth >= 6 || o.getClass().getClassLoader() != a.stack.getClassLoader() || !Live.named(o.getClass()) || a.game.isInstance(o)) continue;
            List<Field> fields = new ArrayList<>();
            for (Class<?> c = o.getClass(); c != null && c.getClassLoader() == a.stack.getClassLoader(); c = c.getSuperclass()) fields.addAll(Adapter.fields(c));
            for (Field f : fields) {
                if (f.getType().isPrimitive() || f.getType().isArray()) continue;
                Object v = f.get(o);
                if (v != null && v != o) queue.add(new Object[] {v, depth + 1});
            }
        }
        return null;
    }

    /** 1.14 to 1.20.1 keep a map for each type of recipe in a map: its values are gone through as one. */
    private static Iterable<?> flat(Iterable<?> elements) {
        List<Object> l = new ArrayList<>();
        for (Object e : elements) {
            if (e instanceof Map) l.addAll(((Map<?, ?>) e).values());
            else l.add(e);
            if (l.size() > 20000) break;
        }
        return l;
    }

    private static Object recipe(Adapter a, Object e) throws ReflectiveOperationException {
        if (e == null || !ours(a, e.getClass()) || e.getClass().isEnum()) return null;
        if (shape(a, e)) return e;
        // Since 1.20.2 each comes in a holder with its id.
        List<Field> f = Adapter.fields(e.getClass());
        if (f.size() != 2) return null;
        for (Field g : f) {
            Object v = g.get(e);
            if (v != null && ours(a, v.getClass()) && (codecType(v) != null || shape(a, v))) return v;
        }
        return null;
    }

    private static boolean result(Adapter a, Object o) {
        for (Field f : Adapter.all(o.getClass())) if (f.getType() == a.stack || f.getType().getSimpleName().equals("ItemStackTemplate")) return true;
        return false;
    }

    /** The game's own class: not the JDK's or a library's. */
    private static boolean ours(Adapter a, Class<?> c) { return Live.named(c) && c.getClassLoader() == a.stack.getClassLoader(); }

    /** Has a result and something to make it of. */
    private static boolean shape(Adapter a, Object o) {
        if (codecType(o) != null) return true;
        boolean result = false, parts = false;
        for (Field f : Adapter.all(o.getClass())) {
            Class<?> t = f.getType();
            if (t == a.stack) result = true;
            else if (List.class.isAssignableFrom(t) || stacksOf(a, t) != null) parts = true;
        }
        return result && parts;
    }

    private static final Map<Class<?>, Class<?>> CODEC_TYPES = new HashMap<>();

    /** The interface of the object that declares a codec of itself, as recipes do; null if there is none. */
    private static synchronized Class<?> codecType(Object o) {
        Class<?> of = o.getClass();
        if (CODEC_TYPES.containsKey(of)) return CODEC_TYPES.get(of);
        ArrayDeque<Class<?>> todo = new ArrayDeque<>();
        for (Class<?> c = of; c != null && Live.isGame(c); c = c.getSuperclass()) Collections.addAll(todo, c.getInterfaces());
        Class<?> found = null;
        while (found == null && !todo.isEmpty()) {
            Class<?> i = todo.poll();
            if (!Live.isGame(i)) continue;
            Collections.addAll(todo, i.getInterfaces());
            if (codec(i) != null) found = i;
        }
        CODEC_TYPES.put(of, found);
        return found;
    }

    private static Field codec(Class<?> i) {
        try {
            for (Field f : i.getDeclaredFields()) {
                Type t = f.getGenericType();
                if (!f.getType().getName().equals("com.mojang.serialization.Codec") || !(t instanceof ParameterizedType)) continue;
                Type of = ((ParameterizedType) t).getActualTypeArguments()[0];
                if (of instanceof ParameterizedType) of = ((ParameterizedType) of).getRawType();
                if (of == i) return f;
            }
        } catch (LinkageError | RuntimeException e) {
            // A signature that cannot be read.
        }
        return null;
    }

    // Reading through the game's codec

    private static void encoded(Recipes.Game game, Adapter a, JsonRecipes.Files files, Book live, Object root, Class<?> type, final List<Object> found) throws Exception {
        final ClassLoader l = a.stack.getClassLoader();
        Class<?> ops = Class.forName("com.mojang.serialization.DynamicOps", false, l);
        final Method encode = Class.forName("com.mojang.serialization.Codec", false, l).getMethod("encodeStart", ops, Object.class);
        final Method result = Class.forName("com.mojang.serialization.DataResult", false, l).getMethod("result");
        Field f = codec(type);
        f.setAccessible(true);
        final Object codec = f.get(null);
        Object json = Class.forName("com.mojang.serialization.JsonOps", false, l).getField("INSTANCE").get(null);
        final Object with = game.run(() -> registries(root, ops, json));
        final List<Object> out = new ArrayList<>();
        final List<Object> unwritten = new ArrayList<>();
        for (int i = 0; i < found.size(); i += 64) {
            final List<Object> part = found.subList(i, Math.min(found.size(), i + 64));
            game.run(() -> {
                for (Object r : part) {
                    Object written = ((Optional<?>) result.invoke(encode.invoke(codec, with, r))).orElse(null);
                    if (written != null) out.add(Json.parse(written.toString()));
                    else unwritten.add(r);
                }
                return null;
            });
        }
        JsonRecipes.parse(files, live, out);
        // A shaped recipe that came from a server has lost its pattern, so the codec cannot write it: its fields are read.
        if (!unwritten.isEmpty()) plain(game, a, live, unwritten);
    }

    /** {@code ops} with the registries of the world that {@code root} belongs to, through a method like registryAccess(). */
    private static Object registries(Object root, Class<?> ops, Object plain) throws Exception {
        for (Class<?> c : Live.inst.getAllLoadedClasses()) {
            if (!c.isInterface() || !Live.named(c) || c.getClassLoader() != ops.getClassLoader() && !Live.isGame(c)) continue;
            Method context = null;
            try {
                for (Method m : c.getDeclaredMethods()) {
                    if (!Modifier.isStatic(m.getModifiers()) && m.getParameterTypes().length == 1 && m.getParameterTypes()[0] == ops && ops.isAssignableFrom(m.getReturnType())) context = m;
                }
                if (context == null) continue;
                for (Method m : root.getClass().getMethods()) {
                    if (m.getParameterTypes().length != 0 || Modifier.isStatic(m.getModifiers()) || !c.isAssignableFrom(m.getReturnType())) continue;
                    m.setAccessible(true);
                    context.setAccessible(true);
                    Object registries = m.invoke(root);
                    if (registries != null) return context.invoke(registries, plain);
                }
            } catch (LinkageError e) {
                // A class that cannot be used.
            }
        }
        // Before 1.20.5 recipes are written without them.
        return plain;
    }

    // Reading by the fields: 1.12 to 1.20.1

    /** How an ingredient tells its stacks: a method or a field with an array of them; null for another class. */
    private static Object stacksOf(Adapter a, Class<?> c) {
        if (!Live.isGame(c) || c == a.stack || c.isArray() || c.isEnum()) return null;
        try {
            Class<?> many = java.lang.reflect.Array.newInstance(a.stack, 0).getClass();
            for (Method m : c.getDeclaredMethods()) {
                if (!Modifier.isStatic(m.getModifiers()) && m.getParameterTypes().length == 0 && m.getReturnType() == many) return m;
            }
            for (Field f : c.getDeclaredFields()) if (!Modifier.isStatic(f.getModifiers()) && f.getType() == many) return f;
        } catch (LinkageError e) {
            // A class that cannot be used.
        }
        return null;
    }

    private static void plain(Recipes.Game game, final Adapter a, final Book live, final List<Object> found) throws Exception {
        final Set<Class<?>> kinds = new java.util.HashSet<>();
        for (Object r : found) kinds.add(r.getClass());
        for (int i = 0; i < found.size(); i += 32) {
            final List<Object> part = found.subList(i, Math.min(found.size(), i + 32));
            game.run(() -> {
                Object me = a.me();
                for (Object r : part) {
                    Object result = null;
                    List<?> list = null;
                    List<Object> single = new ArrayList<>();
                    List<Integer> ints = new ArrayList<>();
                    for (Field f : Adapter.all(r.getClass())) {
                        Class<?> t = f.getType();
                        if (t == a.stack) result = f.get(r);
                        else if (t == int.class) ints.add(f.getInt(r));
                        else if (List.class.isAssignableFrom(t)) list = (List<?>) f.get(r);
                        else if (stacksOf(a, t) != null && f.get(r) != null) single.add(f.get(r));
                    }
                    // Since 1.20.3 a shaped recipe keeps its size and ingredients in an object of its own.
                    if (list == null && single.isEmpty()) for (Field f : Adapter.all(r.getClass())) {
                        if (f.getType() == a.stack || !Live.isGame(f.getType()) || f.getType().isEnum() || f.get(r) == null) continue;
                        List<Integer> size = new ArrayList<>();
                        List<?> inside = null;
                        for (Field g : Adapter.all(f.getType())) {
                            if (g.getType() == int.class) size.add(g.getInt(f.get(r)));
                            else if (List.class.isAssignableFrom(g.getType())) inside = (List<?>) g.get(f.get(r));
                        }
                        if (inside == null || size.size() < 2) continue;
                        list = inside;
                        ints = size;
                        break;
                    }
                    List<?> cells = list != null ? list : single;
                    // A kind made of another, such as the recipe that extends maps, decides by itself what it takes.
                    if (kinds.contains(r.getClass().getSuperclass())) {
                        live.skipped++;
                        continue;
                    }
                    Map<String, Object> made = a.read(me, result);
                    int n = cells.size(), w = n <= 1 ? 1 : n <= 4 ? 2 : 3, h = (n + w - 1) / w;
                    String kind = list != null ? "shapeless" : n == 1 ? "smelting" : "smithing";
                    for (int k = 0; list != null && k + 1 < ints.size(); k++) {
                        int x = ints.get(k), y = ints.get(k + 1);
                        if (x > 0 && y > 0 && x <= 3 && y <= 3 && x * y == n) {
                            kind = "crafting";
                            w = x;
                            h = y;
                            break;
                        }
                    }
                    if (made == null || n == 0 || n > 9) {
                        live.skipped++;
                        continue;
                    }
                    Book.Recipe recipe = new Book.Recipe(kind, w, h);
                    recipe.count = ItemData.count(made);
                    recipe.result = live.item(id(made));
                    for (int k = 0; k < n; k++) recipe.cells[k] = options(a, me, live, cells.get(k));
                    live.add(recipe);
                }
                return null;
            });
        }
    }

    private static Book.Item[] options(Adapter a, Object me, Book live, Object ingredient) throws Exception {
        if (ingredient == null) return null;
        Object how = stacksOf(a, ingredient.getClass()), stacks;
        if (how instanceof Method) {
            ((Method) how).setAccessible(true);
            stacks = ((Method) how).invoke(ingredient);
        } else if (how != null) {
            ((Field) how).setAccessible(true);
            stacks = ((Field) how).get(ingredient);
        } else {
            return null;
        }
        List<Book.Item> l = new ArrayList<>();
        for (int i = 0; stacks != null && i < java.lang.reflect.Array.getLength(stacks); i++) {
            Map<String, Object> m = a.read(me, java.lang.reflect.Array.get(stacks, i));
            if (m != null) l.add(live.item(id(m)));
        }
        // An empty ingredient is an empty cell.
        return l.isEmpty() ? null : l.toArray(new Book.Item[0]);
    }

    /** As the files name it: with the variant of 1.12, unless that stands for any. */
    private static String id(Map<String, Object> m) {
        Object d = m.get("Damage");
        long v = d instanceof Snbt.Num && Version.running() < Version.of(1, 13, 0) ? ((Snbt.Num) d).whole() : 0;
        return ItemData.id(m) + (v > 0 && v < 32767 ? ":" + v : "");
    }
}
