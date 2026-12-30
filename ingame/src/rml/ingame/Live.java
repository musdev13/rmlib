package rml.ingame;

import java.io.IOException;
import java.io.InputStream;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

/**
 * Finds the game's own objects without knowing any obfuscated name. What is looked for, and how it is recognised:
 * - singletons: a static field whose type is its own class;
 * - recipe list: a singleton with a List of 20 or more objects, most of which hold the item stack type;
 * - item stack: the class with a constructor (item or id, int count, int damage); which int is which is learned by
 *   building one with three known numbers;
 * - items and blocks: the static array (up to 1.6) or the registry (since 1.7) of the class the stack refers to;
 * - names: the parameterless String method that answers "item.*" or "tile.*";
 * - pictures: the method of int or stack parameters whose whole body returns one field;
 * - language: a singleton with a Map that has the key of stone.
 * Alpha builds its recipe list only when a crafting grid is first opened; see {@link #wake}.
 * Everything is read; the only objects made are item stacks and one Alpha furnace, which the game never sees.
 */
final class Live {
    static Instrumentation inst;
    private static final int ANY = 32767;

    /** The game has not built its recipes yet. */
    static final class NotYet extends Exception {
        NotYet() { super("no recipes loaded yet"); }
    }

    private final Recipes.Game game;
    private final List<Class<?>> classes = new ArrayList<>();
    private final Map<Class<?>, Field[]> fields = new HashMap<>();
    private final Map<Class<?>, Field> singletons = new LinkedHashMap<>();
    private final Object unsafe;
    private final Method uninitialised;

    // The item stack class and its parts.
    private Class<?> stack, item, block;
    private Constructor<?> make;
    private Field stackItem, stackId, stackCount, stackDamage;
    private Method rawName, shownName;
    private Object[] items, blocks;
    private Object registry;
    private Method registryName, byName, numericId;
    // Pictures
    private Method itemIcon, blockIcon, iconName, renderType, itemTint;
    private Map<?, ?> models;

    Live(Recipes.Game game) {
        this.game = game;
        Object u = null;
        Method m = null;
        try {
            Class<?> c = Class.forName("sun.misc.Unsafe");
            Field f = c.getDeclaredField("theUnsafe");
            f.setAccessible(true);
            u = f.get(null);
            m = c.getMethod("shouldBeInitialized", Class.class);
        } catch (ReflectiveOperationException | RuntimeException e) {
            // Newer Java; versions of the game that need it are fine without.
        }
        unsafe = u;
        uninitialised = m;
        ClassLoader from = loader();
        for (Class<?> c : inst.getAllLoadedClasses()) {
            if (!named(c) || c.getClassLoader() != from || c.isInterface()) continue;
            classes.add(c);
            for (Field f : fields(c)) {
                if (!Modifier.isStatic(f.getModifiers()) || f.getType() != c) continue;
                singletons.put(c, f);
                break;
            }
        }
        Hooks.debug("recipes: " + classes.size() + " game classes, " + singletons.size() + " with an own instance");
    }

    /** Obfuscated classes have no package; mod loaders and new versions use net.minecraft. */
    static boolean named(Class<?> c) {
        String n = c.getName();
        return c.getClassLoader() != null && !c.isArray() && (n.indexOf('.') < 0 || n.startsWith("net.minecraft."));
    }

    private static volatile ClassLoader loader;

    /** The loader that defined most of the game: with a mod loader neither the system's nor LWJGL's. */
    static ClassLoader loader() {
        if (loader != null) return loader;
        Map<ClassLoader, Integer> count = new HashMap<>();
        ClassLoader best = null;
        for (Class<?> c : inst == null ? new Class<?>[0] : inst.getAllLoadedClasses()) {
            if (!named(c)) continue;
            int n = count.merge(c.getClassLoader(), 1, Integer::sum);
            if (best == null || n > count.get(best)) best = c.getClassLoader();
        }
        if (best == null || count.get(best) < 50) return Hooks.lwjgl;
        Hooks.debug("game classes come from " + best);
        return loader = best;
    }

    // Reflection

    /** Declared fields in class file order, accessible; none if a type they need is missing. */
    private Field[] fields(Class<?> c) {
        Field[] f = fields.get(c);
        if (f == null) {
            try {
                f = c.getDeclaredFields();
                for (Field x : f) x.setAccessible(true);
            } catch (LinkageError | RuntimeException e) {
                f = new Field[0];
            }
            fields.put(c, f);
        }
        return f;
    }

    private List<Field> all(Class<?> c) {
        List<Field> l = new ArrayList<>();
        for (; c != null && c != Object.class; c = c.getSuperclass()) for (Field f : fields(c)) if (!Modifier.isStatic(f.getModifiers())) l.add(f);
        return l;
    }

    private static List<Method> methods(Class<?> c, boolean isStatic, Class<?>... args) {
        List<Method> l = new ArrayList<>();
        for (Method m : c.getDeclaredMethods()) {
            if (Modifier.isStatic(m.getModifiers()) != isStatic || !Arrays.equals(m.getParameterTypes(), args)) continue;
            m.setAccessible(true);
            l.add(m);
        }
        return l;
    }

    static boolean isGame(Class<?> c) { return !c.isPrimitive() && !c.isArray() && c.getClassLoader() != null; }

    /** Reading a static field would run the class initialiser of a class the game has not used yet; that is left to the game. */
    private Object single(Class<?> c) throws ReflectiveOperationException {
        if (uninitialised != null && (Boolean) uninitialised.invoke(unsafe, c)) return null;
        return singletons.get(c).get(null);
    }

    private boolean has(Class<?> c, Class<?> fieldType) {
        for (Field f : fields(c)) if (!Modifier.isStatic(f.getModifiers()) && fieldType.isAssignableFrom(f.getType())) return true;
        return false;
    }

    // Language

    /** The game's current translations: a live view, or null. */
    Map<?, ?> language() throws Exception {
        for (final Class<?> c : singletons.keySet()) {
            // Since 1.13 the current language is a subclass of the type that holds it.
            if (!Modifier.isAbstract(c.getModifiers()) && !has(c, Map.class)) continue;
            if (methods(c, false, String.class).isEmpty() && methods(c, false, String.class, String.class).isEmpty()) continue;
            Map<?, ?> m = game.run(() -> translations(single(c)));
            if (m == null) continue;
            languageAt = singletons.get(c);
            return m;
        }
        return null;
    }

    /** Where the language was found; 1.13 and later put a new object there when it changes. */
    private static volatile Field languageAt;

    /** The current translations without another search, or null if they were not found before. */
    static Map<?, ?> languageAgain() throws ReflectiveOperationException {
        return languageAt == null ? null : translations(languageAt.get(null));
    }

    private static Map<?, ?> translations(Object o) throws ReflectiveOperationException {
        for (Class<?> c = o == null ? null : o.getClass(); c != null; c = c.getSuperclass()) for (Field f : c.getDeclaredFields()) {
            if (Modifier.isStatic(f.getModifiers()) || !Map.class.isAssignableFrom(f.getType())) continue;
            f.setAccessible(true);
            Map<?, ?> t = (Map<?, ?>) f.get(o);
            if (t != null && Recipes.stone(t) != null) return t;
        }
        return null;
    }

    // Recipes

    /** Up to 1.11: everything from the running game. */
    void read(Book book, Map<?, ?> now, Map<String, String> english) throws Exception {
        List<Object> list = recipeList();
        if (list == null && wake()) list = recipeList();
        if (list == null) throw new NotYet();
        findStack(list);
        final List<Object[]> parsed = new ArrayList<>();
        parse(list, parsed, book);
        if (parsed.size() < 10) throw new IOException("only " + parsed.size() + " of " + list.size() + " recipes were understood");
        fixSides(parsed);
        Map<String, Object> samples = new HashMap<>();
        for (int i = 0; i < parsed.size(); i += 16) {
            final List<Object[]> part = parsed.subList(i, Math.min(parsed.size(), i + 16));
            game.run(() -> {
                for (Object[] p : part) recipe(p, book, samples);
                return null;
            });
        }
        smelting(book, samples);
        everything(book, samples);
        describe(book, samples, now, english);
    }

    /** 1.12: names, pictures and smelting for a book whose crafting came from files. */
    void complete(Book book, Map<?, ?> now, Map<String, String> english) throws Exception {
        Map<?, ?> furnace = furnace();
        if (furnace == null) throw new NotYet();
        findStack(new ArrayList<>(furnace.values()));
        if (byName == null) throw new IOException("the item registry was not found");
        Map<String, Object> samples = new HashMap<>();
        smelting(book, samples);
        List<Book.Item> todo = new ArrayList<>(book.items.values());
        for (int i = 0; i < todo.size(); i += 32) {
            final List<Book.Item> part = todo.subList(i, Math.min(todo.size(), i + 32));
            game.run(() -> {
                for (Book.Item it : part) {
                    if (samples.containsKey(it.id)) continue;
                    int c = it.id.indexOf(':', it.id.indexOf(':') + 1);
                    Object o = byName.invoke(null, c < 0 ? it.id : it.id.substring(0, c));
                    if (o != null) samples.put(it.id, make.newInstance(o, 1, c < 0 ? 0 : Integer.parseInt(it.id.substring(c + 1))));
                }
                return null;
            });
        }
        everything(book, samples);
        describe(book, samples, now, english);
    }

    /** Adds the items that no recipe mentions, for the picker of the item section. */
    private void everything(final Book book, final Map<String, Object> samples) throws Exception {
        final List<Object> all = new ArrayList<>();
        game.run(() -> {
            if (items != null) for (int id = 1; id < items.length; id++) if (items[id] != null) all.add(id);
            if (items == null && registry instanceof Iterable) for (Object o : (Iterable<?>) registry) all.add(o);
            return null;
        });
        for (int i = 0; i < all.size(); i += 16) {
            final List<Object> part = all.subList(i, Math.min(all.size(), i + 16));
            game.run(() -> {
                for (Object o : part) {
                    Object s = make.newInstance(o, 1, 0);
                    for (int v : variants(s)) item(with(s, v), v, book, samples);
                }
                return null;
            });
        }
    }

    /**
     * Lets the game build its recipe list now instead of at the first crafting grid, with the game's own initialiser on
     * the game's own thread. Only done when every class whose fields that code reads is in use already, so that nothing
     * is started in another order than usual. The class is the one with an own instance and a List as its only fields,
     * whose constructor makes 20 or more objects of one kind.
     */
    private boolean wake() throws Exception {
        if (uninitialised == null || classes.isEmpty()) return false;
        final ClassLoader from = loader();
        String some = classes.get(0).getName().replace('.', '/') + ".class";
        java.net.URL url = from.getResource(some);
        if (url == null || !(url.openConnection() instanceof java.net.JarURLConnection)) return false;
        java.net.JarURLConnection c = (java.net.JarURLConnection) url.openConnection();
        c.setUseCaches(false);
        try (java.util.jar.JarFile jar = c.getJarFile()) {
            for (java.util.jar.JarEntry e : Collections.list(jar.entries())) {
                String n = e.getName();
                if (!n.endsWith(".class") || n.indexOf('/') >= 0 && !n.startsWith("net/minecraft/")) continue;
                final Set<String> owners = new java.util.TreeSet<>();
                try (InputStream in = jar.getInputStream(e)) {
                    if (!buildsRecipes(new ClassReader(in), owners)) continue;
                }
                final String name = n.substring(0, n.length() - 6).replace('/', '.');
                return game.run(() -> {
                    for (String o : owners) {
                        Class<?> k = Class.forName(o.replace('/', '.'), false, from);
                        if ((Boolean) uninitialised.invoke(unsafe, k)) {
                            Hooks.debug("recipes: " + name + " waits for " + o);
                            return false;
                        }
                    }
                    Class<?> k = Class.forName(name, true, from);
                    for (Field f : fields(k)) if (Modifier.isStatic(f.getModifiers()) && f.getType() == k) singletons.put(k, f);
                    Hooks.debug("recipes: " + name + " started");
                    return true;
                });
            }
        }
        return false;
    }

    private static boolean buildsRecipes(final ClassReader r, final Set<String> owners) {
        final String self = "L" + r.getClassName() + ";";
        final int[] seen = new int[4];
        final Map<String, Integer> made = new HashMap<>();
        r.accept(new ClassVisitor(Opcodes.ASM9) {
            @Override public org.objectweb.asm.FieldVisitor visitField(int access, String name, String desc, String sig, Object value) {
                boolean isStatic = (access & Opcodes.ACC_STATIC) != 0;
                seen[isStatic && desc.equals(self) ? 0 : !isStatic && desc.equals("Ljava/util/List;") ? 1 : 2]++;
                return null;
            }

            @Override public MethodVisitor visitMethod(int access, String name, String desc, String sig, String[] ex) {
                if (!name.equals("<init>")) return null;
                return new MethodVisitor(Opcodes.ASM9) {
                    @Override public void visitTypeInsn(int op, String t) { if (op == Opcodes.NEW && !t.startsWith("java/")) made.merge(t, 1, Integer::sum); }
                    @Override public void visitFieldInsn(int op, String owner, String n, String d) { if (op == Opcodes.GETSTATIC && !owner.startsWith("java/")) owners.add(owner); }
                };
            }
        }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        if (seen[0] != 1 || seen[1] != 1 || seen[2] != 0) return false;
        for (int n : made.values()) if (n >= 20) return true;
        return false;
    }

    private List<Object> recipeList() throws Exception {
        List<Object> best = null;
        for (final Class<?> c : singletons.keySet()) {
            if (!has(c, List.class)) continue;
            List<Object> l = game.run(() -> {
                Object o = single(c);
                if (o == null) return null;
                for (Field f : fields(c)) {
                    if (Modifier.isStatic(f.getModifiers()) || !List.class.isAssignableFrom(f.getType())) continue;
                    List<?> v = (List<?>) f.get(o);
                    if (v != null && v.size() >= 20 && v.get(0) != null && isGame(v.get(0).getClass()) && stackType(v) != null) return new ArrayList<Object>(v);
                }
                return null;
            });
            if (l != null && (best == null || l.size() > best.size())) best = l;
        }
        return best;
    }

    private static Constructor<?> counted(Class<?> c) {
        for (Constructor<?> k : c.getDeclaredConstructors()) {
            Class<?>[] p = k.getParameterTypes();
            if (p.length == 3 && p[0] == int.class && p[1] == int.class && p[2] == int.class) return k;
        }
        return null;
    }

    /** The constructor (item, count, damage) for the item type that the stack also keeps in a field. */
    private Constructor<?> itemCounted(Class<?> c) {
        // By field first: a stack also remembers a block, and Java lists constructors in no fixed order.
        for (Field f : fields(c)) {
            if (Modifier.isStatic(f.getModifiers()) || !isGame(f.getType())) continue;
            for (Constructor<?> k : c.getDeclaredConstructors()) {
                Class<?>[] p = k.getParameterTypes();
                if (p.length == 3 && p[0] == f.getType() && p[1] == int.class && p[2] == int.class) return k;
            }
        }
        return null;
    }

    private boolean isStack(Class<?> c) {
        if (!isGame(c) || c.isInterface() || c.isEnum()) return false;
        int ints = 0;
        for (Field f : fields(c)) if (!Modifier.isStatic(f.getModifiers()) && f.getType() == int.class) ints++;
        return ints >= 2 && (counted(c) != null || itemCounted(c) != null);
    }

    /** The stack type held by most of the objects, or null if few hold one. */
    private Class<?> stackType(List<?> l) {
        Map<Class<?>, Integer> votes = new HashMap<>();
        for (Object o : l) {
            if (o == null) continue;
            if (isStack(o.getClass())) votes.merge(o.getClass(), 1, Integer::sum);
            else for (Field f : all(o.getClass())) if (isStack(f.getType())) { votes.merge(f.getType(), 1, Integer::sum); break; }
        }
        for (Map.Entry<Class<?>, Integer> e : votes.entrySet()) if (e.getValue() * 2 > l.size()) return e.getKey();
        return null;
    }

    private void findStack(final List<Object> holders) throws Exception {
        stack = stackType(holders);
        if (stack == null) throw new IOException("the item stack class was not found");
        make = counted(stack);
        final boolean ids = make != null;
        if (!ids) make = itemCounted(stack);
        make.setAccessible(true);
        game.run(() -> {
            Object some = null;
            for (Object h : holders) {
                if (h.getClass() == stack) some = h;
                else for (Field f : all(h.getClass())) if (some == null && f.getType() == stack) some = f.get(h);
                if (some != null) break;
            }
            Object probe;
            if (ids) {
                probe = make.newInstance(1, 7, 3);
            } else {
                for (Field f : fields(stack)) if (!Modifier.isStatic(f.getModifiers()) && f.getType() == make.getParameterTypes()[0]) stackItem = f;
                item = stackItem.getType();
                probe = make.newInstance(stackItem.get(some), 7, 3);
            }
            for (Field f : fields(stack)) {
                if (Modifier.isStatic(f.getModifiers()) || f.getType() != int.class) continue;
                int v = f.getInt(probe);
                if (v == 7 && stackCount == null) stackCount = f;
                else if (v == 3 && stackDamage == null) stackDamage = f;
                else if (v == 1 && ids && stackId == null) stackId = f;
            }
            if (stackCount == null || stackDamage == null || ids && stackId == null) throw new IOException("the fields of the item stack are unknown");
            if (ids) for (Method m : methods(stack, false)) {
                Object[] a = isGame(m.getReturnType()) ? table(m.getReturnType()) : null;
                if (a != null) { items = a; item = m.getReturnType(); }
            }
            for (Constructor<?> k : stack.getDeclaredConstructors()) {
                Class<?>[] p = k.getParameterTypes();
                if (p.length == 0 || !isGame(p[0]) || p[0] == item) continue;
                // Up to 1.6 the block class lists its blocks; Alpha has no constructor (block, count, damage).
                if (table(p[0]) != null || block == null && p.length == 3 && p[1] == int.class && p[2] == int.class) block = p[0];
            }
            if (item == null) throw new IOException("the item class was not found");
            if (block != null) blocks = table(block);
            findNames(some);
            if (!ids) findRegistry(stackItem.get(some));
            return null;
        });
        findIcons();
    }

    /** The static array in which a class lists its own instances by number. */
    private Object[] table(Class<?> c) throws ReflectiveOperationException {
        for (Field f : fields(c)) {
            if (!Modifier.isStatic(f.getModifiers()) || !f.getType().isArray() || f.getType().getComponentType() != c) continue;
            Object[] a = (Object[]) f.get(null);
            if (a != null && a.length >= 256) return a;
        }
        return null;
    }

    private void findNames(Object some) {
        for (Method m : methods(stack, false)) {
            if (m.getReturnType() != String.class || m.getName().equals("toString")) continue;
            String s;
            try {
                s = (String) m.invoke(some);
            } catch (ReflectiveOperationException e) {
                continue;
            }
            if (s != null && (s.startsWith("item.") || s.startsWith("tile."))) rawName = m;
            else if (s != null && !s.isEmpty()) shownName = m;
        }
    }

    private void findRegistry(Object someItem) throws ReflectiveOperationException {
        for (Method m : methods(item, true, String.class)) if (m.getReturnType() == item) byName = m;
        for (Method m : methods(item, true, item)) if (m.getReturnType() == int.class) numericId = m;
        for (Field f : fields(item)) {
            if (!Modifier.isStatic(f.getModifiers()) || !isGame(f.getType())) continue;
            Object r = f.get(null);
            if (r == null) continue;
            for (Class<?> c = r.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
                for (Method m : methods(c, false, Object.class)) {
                    // 1.7 declares the name as a String, later versions as any object.
                    if (m.getReturnType() != Object.class && m.getReturnType() != String.class) continue;
                    try {
                        Object n = m.invoke(r, someItem);
                        if (n == null || n == someItem || !n.toString().matches("[a-z0-9_.-]+:[a-z0-9_./-]+")) continue;
                        registry = r;
                        registryName = m;
                        return;
                    } catch (ReflectiveOperationException e) {
                        // Another method of the registry.
                    }
                }
            }
        }
    }

    // One recipe is {kind, w, h, Object[] cells, result stack}; cells are stacks, lists of stacks, ids or null.

    private void parse(final List<Object> list, final List<Object[]> out, final Book book) throws Exception {
        for (int i = 0; i < list.size(); i += 32) {
            final List<Object> part = list.subList(i, Math.min(list.size(), i + 32));
            game.run(() -> {
                for (Object o : part) {
                    Object[] p = o == null ? null : parse(o);
                    if (p == null) book.skipped++;
                    else out.add(p);
                }
                return null;
            });
        }
    }

    private Object[] parse(Object o) throws ReflectiveOperationException {
        Object result = null, cells = null;
        List<Integer> ints = new ArrayList<>();
        for (Field f : all(o.getClass())) {
            Class<?> t = f.getType();
            if (t == stack && result == null) result = f.get(o);
            else if (t == int.class) ints.add(f.getInt(o));
            else if (cells == null && (t.isArray() && !t.getComponentType().isPrimitive() || t == int[].class || List.class.isAssignableFrom(t))) cells = f.get(o);
        }
        if (result == null || cells == null) return null;
        Object[] c;
        if (cells instanceof int[]) {
            int[] n = (int[]) cells;
            c = new Object[n.length];
            for (int i = 0; i < n.length; i++) c[i] = n[i] < 0 ? null : (Object) n[i];
        } else {
            c = cells instanceof List ? ((List<?>) cells).toArray() : ((Object[]) cells).clone();
        }
        if (c.length == 0) return null;
        for (int i = 0; i + 1 < ints.size(); i++) {
            int a = ints.get(i), b = ints.get(i + 1);
            if (a > 0 && b > 0 && a <= 9 && b <= 9 && a * b == c.length) return new Object[] {"crafting", a, b, c, result};
        }
        if (cells instanceof int[]) return null;
        int w = c.length <= 1 ? 1 : c.length <= 4 ? 2 : 3;
        return new Object[] {"shapeless", w, (c.length + w - 1) / w, c, result};
    }

    /** Swords and shovels make tall recipes far more common than flat ones; if it looks reversed, the fields are. */
    private static void fixSides(List<Object[]> l) {
        int tall = 0, flat = 0;
        for (Object[] p : l) {
            if (!p[0].equals("crafting")) continue;
            if ((Integer) p[1] == 1 && (Integer) p[2] == 3) tall++;
            if ((Integer) p[1] == 3 && (Integer) p[2] == 1) flat++;
        }
        if (flat <= tall) return;
        for (Object[] p : l) if (p[0].equals("crafting")) { Object t = p[1]; p[1] = p[2]; p[2] = t; }
    }

    private void recipe(Object[] p, Book book, Map<String, Object> samples) throws ReflectiveOperationException {
        Book.Recipe r = new Book.Recipe((String) p[0], (Integer) p[1], (Integer) p[2]);
        Object[] cells = (Object[]) p[3];
        for (int i = 0; i < cells.length; i++) r.cells[i] = cells[i] == null ? null : options(cells[i], book, samples);
        r.result = options(p[4], book, samples)[0];
        r.count = Math.max(1, stackCount.getInt(p[4]));
        book.add(r);
    }

    private Book.Item[] options(Object o, Book book, Map<String, Object> samples) throws ReflectiveOperationException {
        List<Book.Item> l = new ArrayList<>();
        if (o instanceof Collection || o instanceof Object[]) {
            for (Object e : o instanceof Object[] ? Arrays.asList((Object[]) o) : (Collection<?>) o) if (e != null) l.addAll(Arrays.asList(options(e, book, samples)));
        } else if (o instanceof Integer) {
            if (items == null || items[(Integer) o] != null) l.add(item(make.newInstance(o, 1, 0), 0, book, samples));
        } else if (o.getClass() == stack) {
            int d = stackDamage.getInt(o);
            if (d >= 0 && d < ANY) l.add(item(o, d, book, samples));
            else for (int v : variants(o)) l.add(item(with(o, v), v, book, samples));
        } else {
            // 1.12 keeps an ingredient object with its stacks in an array.
            for (Field f : all(o.getClass())) if (f.getType().isArray() && f.getType().getComponentType() == stack) return options(f.get(o), book, samples);
        }
        return l.toArray(new Book.Item[0]);
    }

    private Object with(Object s, int damage) throws ReflectiveOperationException {
        return make.newInstance(stackItem != null ? stackItem.get(s) : (Object) stackId.getInt(s), 1, damage);
    }

    /** "Any damage" stands for the kinds that have different names; tools have only one. */
    private List<Integer> variants(Object s) {
        List<Integer> l = new ArrayList<>();
        l.add(0);
        if (rawName == null) return l;
        try {
            Set<Object> seen = Collections.newSetFromMap(new HashMap<>());
            seen.add(rawName.invoke(with(s, 0)));
            for (int d = 1; d < 16; d++) if (seen.add(rawName.invoke(with(s, d)))) l.add(d);
        } catch (ReflectiveOperationException e) {
            // The game does not know such a kind.
        }
        return l;
    }

    private Object itemOf(Object s) throws ReflectiveOperationException {
        if (stackItem != null) return stackItem.get(s);
        int id = stackId.getInt(s);
        return items != null && id >= 0 && id < items.length ? items[id] : null;
    }

    private Book.Item item(Object s, int damage, Book book, Map<String, Object> samples) throws ReflectiveOperationException {
        String id = registry != null ? String.valueOf(registryName.invoke(registry, itemOf(s))) : stackId != null ? "" + stackId.getInt(s) : "?";
        if (damage != 0) id += ":" + damage;
        if (!samples.containsKey(id)) samples.put(id, s);
        return book.item(id);
    }

    // Smelting

    private Map<?, ?> furnace() throws Exception {
        for (final Class<?> c : singletons.keySet()) {
            if (!has(c, Map.class)) continue;
            Map<?, ?> m = game.run(() -> {
                Object o = single(c);
                if (o == null) return null;
                for (Field f : fields(c)) {
                    if (Modifier.isStatic(f.getModifiers()) || !Map.class.isAssignableFrom(f.getType())) continue;
                    Map<?, ?> v = (Map<?, ?>) f.get(o);
                    if (v == null || v.size() < 4) continue;
                    Map.Entry<?, ?> e = v.entrySet().iterator().next();
                    if (e.getValue() == null || (stack != null ? e.getValue().getClass() != stack : !isStack(e.getValue().getClass()))) continue;
                    if (e.getKey() instanceof Integer || e.getKey().getClass() == e.getValue().getClass()) return new LinkedHashMap<Object, Object>(v);
                }
                return null;
            });
            if (m != null) return m;
        }
        return null;
    }

    private void smelting(final Book book, final Map<String, Object> samples) throws Exception {
        final Map<?, ?> m = furnace();
        if (m == null) {
            alphaSmelting(book, samples);
            return;
        }
        game.run(() -> {
            for (Map.Entry<?, ?> e : m.entrySet()) smelt(e.getKey(), e.getValue(), book, samples);
            return null;
        });
    }

    private void smelt(Object from, Object to, Book book, Map<String, Object> samples) throws ReflectiveOperationException {
        Book.Recipe r = new Book.Recipe("smelting", 1, 1);
        r.cells[0] = options(from, book, samples);
        r.result = options(to, book, samples)[0];
        r.count = to instanceof Integer ? 1 : Math.max(1, stackCount.getInt(to));
        book.add(r);
    }

    /** Before the list existed the furnace itself knew: an entity with stacks and a private int -> int, -1 for "nothing". */
    private void alphaSmelting(final Book book, final Map<String, Object> samples) throws Exception {
        if (items == null) return;
        for (final Class<?> c : classes) {
            boolean stacks = false;
            for (Field f : fields(c)) stacks |= !Modifier.isStatic(f.getModifiers()) && f.getType().isArray() && f.getType().getComponentType() == stack;
            if (!stacks) continue;
            Method found = null, fuel = null;
            Constructor<?> k;
            try {
                k = c.getDeclaredConstructor();
                for (Method m : methods(c, false, int.class)) if (Modifier.isPrivate(m.getModifiers()) && m.getReturnType() == int.class) found = m;
                for (Method m : methods(c, false, stack)) if (Modifier.isPrivate(m.getModifiers()) && m.getReturnType() == int.class) fuel = m;
            } catch (NoSuchMethodException | LinkageError e) {
                continue;
            }
            if (found == null || fuel == null) continue;
            final Method smelt = found;
            k.setAccessible(true);
            game.run(() -> {
                Object furnace = k.newInstance();
                for (int id = 1; id < items.length; id++) {
                    if (items[id] == null) continue;
                    int to = (Integer) smelt.invoke(furnace, id);
                    if (to > 0 && to < items.length && items[to] != null) smelt(id, to, book, samples);
                }
                return null;
            });
            return;
        }
    }

    // Names and pictures

    private void describe(final Book book, final Map<String, Object> samples, final Map<?, ?> now, final Map<String, String> english) throws Exception {
        List<Book.Item> todo = new ArrayList<>(book.items.values());
        for (int i = 0; i < todo.size(); i += 16) {
            final List<Book.Item> part = todo.subList(i, Math.min(todo.size(), i + 16));
            game.run(() -> {
                for (Book.Item it : part) {
                    Object s = samples.get(it.id);
                    if (s == null) continue;
                    name(it, s, now, english);
                    try {
                        it.icon = icon(it, s);
                    } catch (ReflectiveOperationException | RuntimeException e) {
                        Hooks.debug("no picture for " + it.id + ": " + e);
                    }
                }
                return null;
            });
        }
    }

    private void name(Book.Item it, Object s, Map<?, ?> now, Map<String, String> english) {
        String raw = call(rawName, s), shown = call(shownName, s);
        String local = raw == null || now == null ? null : (String) now.get(raw + ".name");
        it.english = raw == null ? null : english.get(raw + ".name");
        it.name = local != null ? local : shown != null ? shown : it.english;
        // Technical blocks have a key but no translation, or not even a key.
        it.hidden = it.name == null || it.name.trim().isEmpty() || it.name.startsWith("tile.") || it.name.startsWith("item.") || it.id.equals("minecraft:air");
        String[] own = now == null && english.isEmpty() ? names().get(it.id) : null;
        if (own != null) {
            it.hidden = false;
            it.english = own[0];
            it.name = Recipes.russian ? own[1] : own[0];
            it.also = own[1];
        }
        if (it.name == null) it.name = raw != null ? raw : (Character.isDigit(it.id.charAt(0)) ? "#" : "") + it.id;
        it.name = it.name.trim();
        it.english = it.english == null ? it.name : it.english.trim();
    }

    private static Map<String, String[]> names;

    /** Our own names for the numbers of Alpha, which has no language file: id -> English, Russian. */
    private static Map<String, String[]> names() {
        if (names != null) return names;
        Map<String, String[]> m = new HashMap<>();
        try {
            String text = Art.ownText("items.txt");
            for (String line : text == null ? new String[0] : text.split("\n")) {
                int a = line.indexOf(' '), b = line.indexOf('|');
                if (a > 0 && b > a) m.put(line.substring(0, a), new String[] {line.substring(a + 1, b).trim(), line.substring(b + 1).trim()});
            }
        } catch (IOException e) {
            Hooks.debug("the table of names cannot be read: " + e);
        }
        return names = m;
    }

    private static String call(Method m, Object o) {
        try {
            return m == null ? null : (String) m.invoke(o);
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    private void findIcons() throws Exception {
        itemIcon = getter(item, int.class);
        if (itemIcon == null) itemIcon = getter(item, stack);
        for (Method m : methods(item, false, stack, int.class)) if (m.getReturnType() == int.class && !Modifier.isPrivate(m.getModifiers())) itemTint = m;
        if (block != null && itemIcon != null) {
            blockIcon = getter(block, int.class, int.class);
            // Before 1.5 (side, damage) passes on to (side), which returns the field.
            if (blockIcon == null && getter(block, int.class) != null) blockIcon = forwarder(block, getter(block, int.class));
        }
        if (itemIcon != null && itemIcon.getReturnType() != int.class) {
            for (Method m : itemIcon.getReturnType().getMethods()) if (m.getParameterTypes().length == 0 && m.getReturnType() == String.class && !m.getName().equals("toString")) iconName = m;
        }
        game.run(() -> {
            if (blocks != null) findRenderType();
            if (numericId != null) models = findModels();
            return null;
        });
        Hooks.debug("recipes: stack " + stack.getName() + ", item " + item.getName() + ", names " + (rawName != null) + ", pictures "
                + (models != null ? models.size() + " models" : itemIcon + " / " + blockIcon + " / " + renderType));
    }

    /** Known shapes: sapling 1, torch 2, ladder 8, rail 9. */
    private void findRenderType() {
        int[][] known = {{6, 1}, {50, 2}, {65, 8}, {66, 9}};
        for (Method m : methods(block, false)) {
            if (m.getReturnType() != int.class) continue;
            boolean ok = true;
            try {
                for (int[] k : known) ok = ok && blocks[k[0]] != null && (Integer) m.invoke(blocks[k[0]]) == k[1];
            } catch (ReflectiveOperationException e) {
                ok = false;
            }
            if (ok) renderType = m;
        }
    }

    /** 1.8 to 1.12: the map (item number << 16 | damage) -> model, a few steps away from the main game object. */
    private Map<?, ?> findModels() throws ReflectiveOperationException {
        for (Class<?> c : singletons.keySet()) {
            if (all(c).size() < 40) continue;
            Object root = single(c);
            if (root == null) continue;
            Set<Object> seen = Collections.newSetFromMap(new IdentityHashMap<>());
            ArrayDeque<Object[]> queue = new ArrayDeque<>();
            queue.add(new Object[] {root, 0});
            while (!queue.isEmpty() && seen.size() < 3000) {
                Object[] at = queue.poll();
                if (!seen.add(at[0])) continue;
                for (Field f : all(at[0].getClass())) {
                    if (f.getType().isPrimitive()) continue;
                    Object v = f.get(at[0]);
                    if (v instanceof Map && !((Map<?, ?>) v).isEmpty()) {
                        Map.Entry<?, ?> e = ((Map<?, ?>) v).entrySet().iterator().next();
                        if (e.getKey() instanceof Integer && String.valueOf(e.getValue()).endsWith("#inventory")) return (Map<?, ?>) v;
                    } else if (v != null && isGame(v.getClass()) && (Integer) at[1] < 3) {
                        queue.add(new Object[] {v, (Integer) at[1] + 1});
                    }
                }
            }
        }
        return null;
    }

    private Object icon(Book.Item it, Object s) throws ReflectiveOperationException {
        Object i = itemOf(s);
        int damage = stackDamage.getInt(s);
        if (i == null) return null;
        if (itemIcon == null) {
            if (numericId == null) return null;
            Object m = models == null ? null : models.get((Integer) numericId.invoke(null, i) << 16 | damage);
            int c = it.id.indexOf(':', it.id.indexOf(':') + 1);
            return Icons.model(it.id, m == null ? c < 0 ? it.id : it.id.substring(0, c) : m.toString().replace("#inventory", ""));
        }
        int id = stackId != null ? stackId.getInt(s) : numericId != null ? (Integer) numericId.invoke(null, i) : -1;
        Object b = blocks != null && id > 0 && id < blocks.length && id < 256 ? blocks[id] : null;
        int shape = b == null || renderType == null || blockIcon == null ? -1 : (Integer) renderType.invoke(b);
        if (shape >= 0 && Icons.solid(shape)) {
            int d = shape == 16 ? 1 : damage;
            String[] t = new String[3];
            int[] side = {1, 3, 4};
            for (int n = 0; n < 3; n++) t[n] = picture(blockIcon.invoke(b, side[n], d), true);
            return Icons.block(id, shape, t, bounds(b));
        }
        String p = picture(itemIcon.invoke(i, itemIcon.getParameterTypes()[0] == stack ? s : (Object) damage), b != null);
        int tint = itemTint == null ? 0xFFFFFF : (Integer) itemTint.invoke(i, s, 0) & 0xFFFFFF;
        return p == null ? null : Icons.flat(p, tint);
    }

    /** "terrain#n" or "items#n" for a cell of a sheet, else the name of a picture file. */
    private String picture(Object icon, boolean terrain) throws ReflectiveOperationException {
        if (icon == null) return null;
        if (icon instanceof Integer) return (terrain ? "terrain#" : "items#") + icon;
        return iconName == null ? null : (terrain ? "block:" : "item:") + iconName.invoke(icon);
    }

    /** The six numbers of a block's box are its first six doubles. */
    private double[] bounds(Object b) throws ReflectiveOperationException {
        double[] d = new double[6];
        int n = 0;
        for (Field f : fields(block)) if (n < 6 && !Modifier.isStatic(f.getModifiers()) && f.getType() == double.class) d[n++] = f.getDouble(b);
        for (int i = 0; i < 3; i++) if (n < 6 || d[i] < 0 || d[i + 3] > 1 || d[i] >= d[i + 3]) return new double[] {0, 0, 0, 1, 1, 1};
        return d;
    }

    // Methods recognised by their code

    /** A method with these parameters whose whole body is "return this.field"; objects are preferred to numbers. */
    private Method getter(Class<?> c, Class<?>... args) throws IOException {
        Method best = null;
        for (String[] m : bodies(c)) {
            if (!m[2].equals("this field return")) continue;
            Method f = find(c, m, args);
            if (f == null || f.getReturnType() != int.class && !isGame(f.getReturnType())) continue;
            if (best == null || best.getReturnType() == int.class) best = f;
        }
        return best;
    }

    /** A method (int, int) that only passes its first parameter on to {@code to}. */
    private Method forwarder(Class<?> c, Method to) throws IOException {
        for (String[] m : bodies(c)) {
            if (m[2].equals("this int1 " + to.getName() + Type.getMethodDescriptor(to) + " return")) return find(c, m, int.class, int.class);
        }
        return null;
    }

    private static Method find(Class<?> c, String[] m, Class<?>... args) {
        for (Method x : methods(c, false, args)) if (x.getName().equals(m[0]) && Type.getMethodDescriptor(x).equals(m[1])) return x;
        return null;
    }

    /** Name, descriptor and a short form of the code of every method. */
    private static List<String[]> bodies(Class<?> c) throws IOException {
        final List<String[]> out = new ArrayList<>();
        InputStream in = c.getClassLoader().getResourceAsStream(c.getName().replace('.', '/') + ".class");
        if (in == null) return out;
        try (InputStream i = in) {
            new ClassReader(i).accept(new ClassVisitor(Opcodes.ASM9) {
                @Override public MethodVisitor visitMethod(int access, final String name, final String desc, String sig, String[] ex) {
                    final StringBuilder b = new StringBuilder();
                    return new MethodVisitor(Opcodes.ASM9) {
                        private void add(String s) { if (b.length() < 200) b.append(b.length() > 0 ? " " : "").append(s); }
                        @Override public void visitVarInsn(int op, int slot) { add(op == Opcodes.ALOAD && slot == 0 ? "this" : op == Opcodes.ILOAD ? "int" + slot : "var"); }
                        @Override public void visitFieldInsn(int op, String owner, String n, String d) { add(op == Opcodes.GETFIELD ? "field" : "other"); }
                        @Override public void visitMethodInsn(int op, String owner, String n, String d, boolean itf) { add(n + d); }
                        @Override public void visitInsn(int op) { add(op == Opcodes.IRETURN || op == Opcodes.ARETURN ? "return" : "insn"); }
                        @Override public void visitIntInsn(int op, int v) { add("const"); }
                        @Override public void visitLdcInsn(Object v) { add("const"); }
                        @Override public void visitTypeInsn(int op, String t) { add("type"); }
                        @Override public void visitJumpInsn(int op, org.objectweb.asm.Label l) { add("jump"); }
                        @Override public void visitIincInsn(int v, int n) { add("inc"); }
                        @Override public void visitTableSwitchInsn(int a, int z, org.objectweb.asm.Label d, org.objectweb.asm.Label... l) { add("jump"); }
                        @Override public void visitLookupSwitchInsn(org.objectweb.asm.Label d, int[] k, org.objectweb.asm.Label[] l) { add("jump"); }
                        @Override public void visitEnd() { out.add(new String[] {name, desc, b.toString()}); }
                    };
                }
            }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        }
        return out;
    }
}
