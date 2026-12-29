package rml.ingame;

import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Executable;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Proxy;
import java.util.HashMap;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Executor;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

/**
 * The game's state found by the shape of its classes:
 * - game: the class with an own static instance that has a player;
 * - player: a field whose class (or a parent) has an inventory;
 * - inventory: two or more arrays or lists of stacks and a field that points back to the player; its public int is the slot;
 * - stack: what these arrays hold; it is read and made through its own compound tag, as the game does to save it;
 * - server: the field of a type derived from net.minecraft.server.MinecraftServer, a name every version keeps.
 */
abstract class Adapter implements GameState {
    private static final String SERVER = "net.minecraft.server.MinecraftServer";

    final Class<?> game, base, stack;
    final Field instance, player, inventory, chosen, main;
    private final Executable make;
    private final Method write;
    private final Tags tags;
    /** The other arrays of the inventory; null if the version has none. */
    private Field armour, offhand;
    private boolean sought;
    private Method wear;
    private boolean wearSought;
    private final Map<String, Integer> worn = new java.util.HashMap<>();

    /** Finds the adapter for the running version; an exception says what is missing. Reads types only. */
    static Adapter find() throws Exception {
        ClassLoader from = Live.loader();
        List<Class<?>> classes = new ArrayList<>();
        for (Class<?> c : Live.inst.getAllLoadedClasses()) if (Live.named(c) && c.getClassLoader() == from) classes.add(c);
        for (Class<?> c : classes) {
            if (c.isInterface()) continue;
            Field own = null;
            int n = 0;
            List<Field> mine = new ArrayList<>();
            for (Field f : declared(c)) {
                f.setAccessible(true);
                if (!Modifier.isStatic(f.getModifiers())) mine.add(f);
                else if (f.getType() == c) own = f;
            }
            if (own == null || mine.size() < 40) continue;
            Field server = null, player = null, inventory = null;
            for (Field f : mine) {
                for (Class<?> t = f.getType(); t != null && Live.isGame(t); t = t.getSuperclass()) {
                    if (t.getName().equals(SERVER)) server = f;
                    if (inventory != null) continue;
                    for (Field g : fields(t)) if (inventory == null && isInventory(g.getType(), t)) { player = f; inventory = g; }
                }
            }
            if (inventory == null) continue;
            if (server == null) return new Old(c, own, player, inventory, classes);
            Field tree = commandTree(player);
            return tree != null ? new Modern(c, own, player, inventory, classes, server, tree) : new Middle(c, own, player, inventory, classes, server);
        }
        throw new IOException("the player was not found");
    }

    private static boolean isInventory(Class<?> c, Class<?> owner) {
        if (!Live.isGame(c) || c.isInterface()) return false;
        int stacks = 0;
        boolean back = false, slot = false;
        for (Field f : fields(c)) {
            Class<?> t = f.getType();
            slot |= t == int.class && Modifier.isPublic(f.getModifiers());
            if (t.isArray() ? Live.isGame(t.getComponentType()) : Live.isGame(t) && List.class.isAssignableFrom(t)) stacks++;
            back |= t != Object.class && t.isAssignableFrom(owner) && Live.isGame(t);
        }
        return stacks >= 2 && back && slot;
    }

    /** The player's field whose object holds the tree of commands that the server sent. */
    private static Field commandTree(Field player) {
        for (Field f : fields(player.getType())) if (Live.isGame(f.getType()) && dispatcher(f.getType()) != null) return f;
        return null;
    }

    static Field dispatcher(Class<?> c) {
        for (; c != null && Live.isGame(c); c = c.getSuperclass()) for (Field f : fields(c)) if (f.getType().getName().equals("com.mojang.brigadier.CommandDispatcher")) return f;
        return null;
    }

    Adapter(Class<?> game, Field instance, Field player, Field inventory, List<Class<?>> classes) throws Exception {
        this.game = game;
        this.instance = instance;
        this.player = player;
        this.inventory = inventory;
        instance.setAccessible(true);
        base = inventory.getDeclaringClass();
        Hooks.debug("item: game " + game.getName() + ", player " + player + ", inventory " + inventory);
        Field slot = null, first = null;
        for (Field f : fields(inventory.getType())) {
            Class<?> t = f.getType();
            if (slot == null && t == int.class && Modifier.isPublic(f.getModifiers())) slot = f;
            if (first == null && (t.isArray() && Live.isGame(t.getComponentType()) || Live.isGame(t) && List.class.isAssignableFrom(t))) first = f;
        }
        if (slot == null) throw new IOException("the chosen slot was not found");
        chosen = slot;
        main = first;
        stack = first.getType().isArray() ? first.getType().getComponentType() : first.getGenericType() instanceof ParameterizedType
                && ((ParameterizedType) first.getGenericType()).getActualTypeArguments()[0] instanceof Class ? (Class<?>) ((ParameterizedType) first.getGenericType()).getActualTypeArguments()[0] : null;
        if (stack == null) throw new IOException("the item stack class was not found");
        Method save = null;
        Executable load = null;
        for (Method m : stack.getDeclaredMethods()) {
            Class<?>[] p = m.getParameterTypes();
            if (Modifier.isStatic(m.getModifiers()) || p.length != 1 || p[0] != m.getReturnType() || !Live.isGame(p[0]) || p[0].isInterface()) continue;
            for (Field f : fields(p[0])) if (f.getType() == Map.class) save = m;
        }
        if (save == null) throw new IOException("item stacks are not saved as a tag in this version");
        Class<?> compound = save.getReturnType();
        for (Constructor<?> k : stack.getDeclaredConstructors()) if (k.getParameterTypes().length == 1 && k.getParameterTypes()[0] == compound) load = k;
        for (Method m : stack.getDeclaredMethods()) {
            if (Modifier.isStatic(m.getModifiers()) && m.getReturnType() == stack && m.getParameterTypes().length == 1 && m.getParameterTypes()[0] == compound) load = m;
        }
        if (load == null) throw new IOException("item stacks cannot be made from a tag in this version");
        save.setAccessible(true);
        load.setAccessible(true);
        write = save;
        make = load;
        tags = new Tags(compound, classes);
    }

    // Reflection

    private static Field[] declared(Class<?> c) {
        try {
            return c.getDeclaredFields();
        } catch (LinkageError e) {
            return new Field[0];
        }
    }

    /** The fields of a class's own objects, accessible, in class file order. */
    static List<Field> fields(Class<?> c) {
        List<Field> l = new ArrayList<>();
        for (Field f : declared(c)) {
            if (Modifier.isStatic(f.getModifiers())) continue;
            f.setAccessible(true);
            l.add(f);
        }
        return l;
    }

    static List<Field> all(Class<?> c) {
        List<Field> l = new ArrayList<>();
        for (; c != null && Live.isGame(c); c = c.getSuperclass()) l.addAll(fields(c));
        return l;
    }

    static Method method(Class<?> c, Class<?> returns, Class<?>... args) {
        for (Method m : c.getDeclaredMethods()) {
            if (Modifier.isStatic(m.getModifiers()) || m.getReturnType() != returns || !java.util.Arrays.equals(m.getParameterTypes(), args)) continue;
            m.setAccessible(true);
            return m;
        }
        return null;
    }

    // Reading

    final Object mc() throws ReflectiveOperationException { return instance.get(null); }

    final Object me() throws ReflectiveOperationException {
        Object g = mc();
        return g == null ? null : player.get(g);
    }

    @Override public boolean inWorld() throws Exception { return me() != null && inventory.get(me()) != null; }

    @Override public int slot() throws Exception { return Math.max(0, Math.min(8, chosen.getInt(inventory.get(me())))); }

    /** The stacks of a player: the array or list itself. */
    final Object stacks(Object player) throws ReflectiveOperationException { return main.get(inventory.get(player)); }

    static Object at(Object stacks, int i) { return stacks instanceof List ? ((List<?>) stacks).get(i) : ((Object[]) stacks)[i]; }

    @SuppressWarnings("unchecked")
    static void put(Object stacks, int i, Object stack) {
        if (stacks instanceof List) ((List<Object>) stacks).set(i, stack);
        else ((Object[]) stacks)[i] = stack;
    }

    private Map<String, Object> read(Object s) throws Exception {
        if (s == null) return null;
        Map<String, Object> m = Json.map(tags.read(write.invoke(s, tags.compound())));
        return m == null || ItemData.count(m) <= 0 || ItemData.id(m).isEmpty() || ItemData.id(m).equals("minecraft:air") ? null : m;
    }

    private static int size(Object stacks) { return stacks instanceof List ? ((List<?>) stacks).size() : ((Object[]) stacks).length; }

    /**
     * The armour is the next array of stacks of four, the other hand the one of one. Their sizes are only known from a
     * player, so they are looked for when one is in a world.
     */
    private void others() {
        if (sought) return;
        try {
            Object own = me() == null ? null : inventory.get(me());
            if (own == null) return;
            for (Field f : fields(inventory.getType())) {
                Class<?> t = f.getType();
                if (f.equals(main) || !(t.isArray() ? t.getComponentType() == stack : Live.isGame(t) && List.class.isAssignableFrom(t))) continue;
                Object v = f.get(own);
                int n = v == null ? 0 : size(v);
                if (n == 4 && armour == null) armour = f;
                if (n == 1 && offhand == null) offhand = f;
            }
            sought = true;
            Hooks.debug("item: armour " + armour + ", other hand " + offhand);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    @Override public boolean has(int slot) {
        others();
        return slot >= 0 && (slot < Slots.ARMOUR || (slot == Slots.OFFHAND ? offhand != null : slot < Slots.OFFHAND && armour != null));
    }

    final Object array(Object player, int slot) throws ReflectiveOperationException {
        return (slot < Slots.ARMOUR ? main : slot == Slots.OFFHAND ? offhand : armour).get(inventory.get(player));
    }

    static int index(int slot) { return slot < Slots.ARMOUR ? slot : slot == Slots.OFFHAND ? 0 : slot - Slots.ARMOUR; }

    @Override public Map<String, Object> get(int slot) throws Exception { return has(slot) ? read(at(array(me(), slot), index(slot))) : null; }

    final Change.Stacks stacksOf(final Object player) {
        return new Change.Stacks() {
            @Override public Object raw(int slot) throws Exception { return at(array(player, slot), index(slot)); }
            @Override public Map<String, Object> read(Object s) throws Exception { return Adapter.this.read(s); }
            @Override public Object make(Map<String, Object> data) throws Exception { return data == null ? nothing() : build(data); }
            @Override public void put(int slot, Object s) throws Exception { Adapter.put(array(player, slot), index(slot), s); }
        };
    }

    /** Where stacks are in arrays, an empty slot is null; lists since 1.11 take an empty stack instead. */
    private Object nothing() throws Exception {
        if (!List.class.isAssignableFrom(main.getType())) return null;
        Map<String, Object> m = ItemData.create(kind(), "minecraft:air");
        m.put("Count", new Snbt.Num(0, 'b'));
        Object tag = tags.write(m);
        return make instanceof Constructor ? ((Constructor<?>) make).newInstance(tag) : ((Method) make).invoke(null, tag);
    }

    /** Runs a change here and marks it done, whatever happens. */
    static void perform(Change c, Change.Stacks s) {
        try {
            c.apply(s);
        } catch (ItemData.Problem p) {
            c.problem = p;
        } catch (Throwable t) {
            System.err.println("[rml-ingame] the item could not be changed");
            t.printStackTrace();
            c.problem = new ItemData.Problem("That did not work in this version", "В этой версии это не получилось");
        } finally {
            c.done = true;
        }
    }

    /** The stack's own question: the parameterless number that is 1561 for a diamond pickaxe and 250 for an iron one. */
    @Override public int durability(Map<String, Object> item) {
        try {
            if (!wearSought) {
                wearSought = true;
                Object diamond = sample("278", "minecraft:diamond_pickaxe"), iron = sample("257", "minecraft:iron_pickaxe");
                for (Method m : stack.getDeclaredMethods()) {
                    if (wear != null || diamond == null || iron == null || Modifier.isStatic(m.getModifiers()) || m.getReturnType() != int.class || m.getParameterTypes().length != 0) continue;
                    m.setAccessible(true);
                    if ((Integer) m.invoke(diamond) == 1561 && (Integer) m.invoke(iron) == 250) wear = m;
                }
                Hooks.debug("item: durability " + wear);
            }
            if (wear == null) return 0;
            String id = ItemData.id(item);
            Integer n = worn.get(id);
            if (n == null) worn.put(id, n = (Integer) wear.invoke(build(ItemData.create(kind(), id))));
            return n;
        } catch (Exception e) {
            return 0;
        }
    }

    private Method size;
    private boolean sizeSought;
    private final Map<String, Integer> sizes = new HashMap<>();

    /** The stack's parameterless number that is 64 for stone, 1 for a pickaxe and 16 for a snowball. */
    @Override public int maxStack(Map<String, Object> item) {
        try {
            if (!sizeSought) {
                sizeSought = true;
                Object stone = sample("1", "minecraft:stone"), pick = sample("278", "minecraft:diamond_pickaxe"), ball = sample("332", "minecraft:snowball");
                for (Method m : stack.getDeclaredMethods()) {
                    if (size != null || stone == null || pick == null || ball == null || Modifier.isStatic(m.getModifiers()) || m.getReturnType() != int.class || m.getParameterTypes().length != 0) continue;
                    m.setAccessible(true);
                    if ((Integer) m.invoke(stone) == 64 && (Integer) m.invoke(pick) == 1 && (Integer) m.invoke(ball) == 16) size = m;
                }
                Hooks.debug("item: stack size " + size);
            }
            if (size == null) return 64;
            String key = ItemData.id(item);
            Integer n = sizes.get(key);
            if (n == null) sizes.put(key, n = (Integer) size.invoke(build(ItemData.create(kind(), key))));
            return n > 0 && n <= 64 ? n : 64;
        } catch (Exception e) {
            return 64;
        }
    }

    private Object sample(String number, String name) {
        for (String id : new String[] {number, name}) {
            try {
                return build(ItemData.create(kind(), id));
            } catch (Exception e) {
                // This version names items the other way.
            }
        }
        return null;
    }

    @Override public int have(String id) throws Exception {
        Object s = stacks(me());
        int n = 0;
        for (int i = 0; i < (s instanceof List ? ((List<?>) s).size() : ((Object[]) s).length); i++) {
            Map<String, Object> m = read(at(s, i));
            if (m != null && ItemData.id(m).equals(id)) n += ItemData.count(m);
        }
        return n;
    }

    @Override public String player() throws Exception {
        for (Field f : fields(game)) {
            Class<?> t = f.getType();
            if (!Live.isGame(t)) continue;
            List<Field> texts = new ArrayList<>();
            for (Field g : fields(t)) if (g.getType() == String.class) texts.add(g);
            if (texts.size() < 2) continue;
            for (Constructor<?> k : t.getDeclaredConstructors()) {
                Class<?>[] p = k.getParameterTypes();
                if (p.length < 2 || p[0] != String.class || p[1] != String.class) continue;
                Object o = f.get(mc()), n = o == null ? null : texts.get(0).get(o);
                if (n instanceof String && ((String) n).matches("[A-Za-z0-9_]{1,16}")) return (String) n;
            }
        }
        throw new IOException("the player's name was not found");
    }

    @Override public List<String> chat() throws Exception { return Collections.emptyList(); }

    @Override public double[] position() throws Exception {
        Object me = me();
        return me == null ? null : Probe.position(me);
    }

    @Override public Object game() throws Exception { return mc(); }

    @Override public String place() throws Exception {
        if (local()) return Points.world(Disk.gameDir(System.getProperty("sun.java.command"), System.getProperty("user.dir", ".")));
        String a = Probe.address(session());
        return "server:" + (a == null ? "" : a);
    }

    // Making

    /** A new stack, checked: a stack of an item the game does not have would crash it. */
    final Object build(Map<String, Object> item) throws Exception {
        ItemData.check(item);
        Object tag = tags.write(item), s;
        try {
            s = make instanceof Constructor ? ((Constructor<?>) make).newInstance(tag) : ((Method) make).invoke(null, tag);
        } catch (java.lang.reflect.InvocationTargetException e) {
            Hooks.debug("the game rejects " + Snbt.line(item) + ": " + e.getCause());
            throw new ItemData.Problem("The game does not accept this data", "Игра не принимает эти данные");
        }
        Map<String, Object> back = s == null || !known(s) ? null : read(s);
        String id = ItemData.id(item);
        if (back == null || !ItemData.id(back).equals(id) && !ItemData.id(back).equals("minecraft:" + id)) throw new ItemData.Problem("The game has no item " + id, "В игре нет предмета " + id);
        return s;
    }

    /** Whether the number of a stack stands for an item: where items are numbers, a static table of 256 or more lists them. */
    private boolean known(Object s) throws ReflectiveOperationException {
        for (Method m : stack.getDeclaredMethods()) {
            Class<?> r = m.getReturnType();
            if (Modifier.isStatic(m.getModifiers()) || m.getParameterTypes().length != 0 || !Live.isGame(r)) continue;
            for (Field f : declared(r)) {
                if (!Modifier.isStatic(f.getModifiers()) || !f.getType().isArray() || f.getType().getComponentType() != r) continue;
                f.setAccessible(true);
                Object[] table = (Object[]) f.get(null);
                if (table == null || table.length < 256) continue;
                m.setAccessible(true);
                try {
                    return m.invoke(s) != null;
                } catch (java.lang.reflect.InvocationTargetException e) {
                    // A number beyond the table.
                    return false;
                }
            }
        }
        return true;
    }

    @Override public Map<String, Object> normal(Map<String, Object> item) throws Exception { return read(build(item)); }

    @Override public int longest() throws Exception { return List.class.isAssignableFrom(main.getType()) ? 256 : 100; }

    // Chat commands, up to 1.18

    private Class<?> chatOf;
    private Method say;
    private Field connection;

    /** The player's method (String) that makes a packet of the text and hands it to the connection. */
    final void findChat(Class<?> c) throws IOException {
        if (chatOf == c) return;
        chatOf = c;
        say = null;
        connection = null;
        InputStream in = c.getClassLoader().getResourceAsStream(c.getName().replace('.', '/') + ".class");
        if (in == null) return;
        final String[] found = new String[2];
        try (InputStream i = in) {
            new ClassReader(i).accept(new ClassVisitor(Opcodes.ASM9) {
                @Override public MethodVisitor visitMethod(int access, final String name, String desc, String sig, String[] ex) {
                    if (!desc.equals("(Ljava/lang/String;)V") || (access & Opcodes.ACC_STATIC) != 0) return null;
                    return new MethodVisitor(Opcodes.ASM9) {
                        private String field;
                        private boolean made, sent;
                        @Override public void visitFieldInsn(int op, String owner, String n, String d) { if (op == Opcodes.GETFIELD && field == null) field = n; }
                        @Override public void visitMethodInsn(int op, String owner, String n, String d, boolean itf) {
                            if (n.equals("<init>") && d.equals("(Ljava/lang/String;)V") && !owner.startsWith("java/")) made = true;
                            else if (made && field != null && Type.getArgumentTypes(d).length == 1 && Type.getReturnType(d) == Type.VOID_TYPE) sent = true;
                        }
                        @Override public void visitEnd() {
                            if (!sent || found[0] != null) return;
                            found[0] = name;
                            found[1] = field;
                        }
                    };
                }
            }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        }
        if (found[0] == null) return;
        try {
            say = c.getDeclaredMethod(found[0], String.class);
            say.setAccessible(true);
        } catch (NoSuchMethodException e) {
            throw new IOException(e);
        }
        for (Field f : all(c)) if (connection == null && f.getName().equals(found[1])) connection = f;
    }

    @Override public Object session() throws Exception {
        if (local()) return null;
        findChat(me().getClass());
        return connection == null ? null : connection.get(me());
    }

    @Override public void command(String line) throws Exception {
        findChat(me().getClass());
        if (say == null) throw new IOException("the way to send a chat line was not found");
        say.invoke(me(), "/" + line);
    }

    /** Lines of the chat: objects of one String and some numbers in a list of the overlay, the newest first. */
    final List<String> lines() throws ReflectiveOperationException {
        for (Field f : fields(game)) {
            Object o = Live.isGame(f.getType()) ? f.get(mc()) : null;
            if (o == null || o == me()) continue;
            List<String> l = lines(o);
            if (l == null) for (Field g : all(o.getClass())) if (l == null && Live.isGame(g.getType()) && g.get(o) != null && g.get(o) != mc()) l = lines(g.get(o));
            if (l != null) return l;
        }
        return Collections.emptyList();
    }

    private static List<String> lines(Object o) throws ReflectiveOperationException {
        for (Field f : all(o.getClass())) {
            if (!List.class.isAssignableFrom(f.getType())) continue;
            List<?> v = (List<?>) f.get(o);
            if (v == null || v.isEmpty() || v.get(0) == null || !Live.isGame(v.get(0).getClass())) continue;
            Field text = null;
            boolean only = true;
            for (Field g : all(v.get(0).getClass())) {
                only &= g.getType() == int.class || g.getType() == String.class && text == null;
                if (g.getType() == String.class) text = g;
            }
            if (!only || text == null) continue;
            List<String> l = new ArrayList<>();
            for (int i = 0; i < v.size() && i < 20; i++) l.add(String.valueOf(text.get(v.get(i))));
            return l;
        }
        return null;
    }

    /** Up to 1.2.5: in singleplayer the only world is the client's, and there are no game modes the menu could use. */
    private static final class Old extends Adapter {
        Old(Class<?> c, Field own, Field player, Field inventory, List<Class<?>> classes) throws Exception { super(c, own, player, inventory, classes); }

        @Override public ItemData.Kind kind() { return ItemData.Kind.OLD; }
        /** On a server the player is of a class derived from the usual one. */
        @Override public boolean local() throws Exception { return me().getClass() == player.getType(); }
        @Override public String mode() { return null; }
        @Override public Boolean may(String command) { return null; }
        @Override public List<String> chat() throws Exception { return lines(); }

        @Override public Object world() throws Exception { return local() ? me() : session(); }

        @Override public void change(Change c) throws Exception {
            if (!local()) throw new IllegalStateException("not on a server");
            perform(c, stacksOf(me()));
        }
    }

    /** 1.3 to 1.12: a server inside the game holds the world in singleplayer. */
    private static class Middle extends Adapter {
        private final Field server;
        private Field control, mode;
        private Method creative, may;

        Middle(Class<?> c, Field own, Field player, Field inventory, List<Class<?>> classes, Field server) throws Exception {
            super(c, own, player, inventory, classes);
            this.server = server;
            // The controller has the game mode and sends the creative inventory's changes.
            for (Field f : fields(c)) {
                if (!Live.isGame(f.getType()) || control != null) continue;
                Method m = method(f.getType(), void.class, stack, int.class);
                if (m == null) continue;
                for (Field g : fields(f.getType())) if (g.getType().isEnum() && mode == null) mode = g;
                if (mode == null) continue;
                control = f;
                creative = m;
            }
            if (control == null) throw new IOException("the game mode was not found");
            may = method(player.getType(), boolean.class, int.class, String.class);
        }

        @Override public ItemData.Kind kind() { return ItemData.Kind.MIDDLE; }
        @Override public boolean local() throws Exception { return server.get(mc()) != null; }

        @Override public String mode() throws Exception {
            Object c = control.get(mc()), m = c == null ? null : mode.get(c);
            return m == null ? null : ((Enum<?>) m).name();
        }

        /** Since 1.9 the server tells the player's level; the game's own question for command blocks compares it. */
        @Override public Boolean may(String command) throws Exception { return may == null ? null : Rights.level((Boolean) may.invoke(me(), 2, command)); }
        @Override public List<String> chat() throws Exception { return may == null ? lines() : Collections.emptyList(); }

        @Override public Object world() throws Exception { return local() ? server.get(mc()) : session(); }

        @Override public void change(final Change c) throws Exception {
            final Object host = server.get(mc());
            if (host == null) {
                if (!"CREATIVE".equals(mode())) throw new IllegalStateException("not in creative mode");
                perform(c, stacksOf(me()));
                if (c.problem != null) return;
                for (int slot : c.slots) creative.invoke(control.get(mc()), at(array(me(), slot), index(slot)), Slots.window(slot));
                return;
            }
            final String name = nameOf(me());
            onServer(host, () -> {
                try {
                    Object p = twin(host, name);
                    if (p == null) throw new IOException("the player was not found on the server's side");
                    // The server compares its stacks every tick and sends what changed.
                    perform(c, stacksOf(p));
                    Hooks.debug("item changed on the server's thread " + Thread.currentThread().getName() + (c.problem == null ? "" : ": " + c.problem.en));
                } catch (Throwable t) {
                    System.err.println("[rml-ingame] the item could not be changed");
                    t.printStackTrace();
                    c.problem = new ItemData.Problem("That did not work in this version", "В этой версии это не получилось");
                    c.done = true;
                }
            });
        }

        private String nameOf(Object player) throws ReflectiveOperationException {
            Object n = null;
            for (Field f : fields(base)) {
                Object v = f.getType().getName().equals("com.mojang.authlib.GameProfile") || f.getType() == String.class ? f.get(player) : null;
                if (v == null || n != null) continue;
                n = v instanceof String ? v : v.getClass().getMethod("getName").invoke(v);
            }
            return (String) n;
        }

        /** The same player as the integrated server has it, from the list of players one step away. */
        private Object twin(Object host, String name) throws ReflectiveOperationException {
            for (Field f : all(host.getClass())) {
                Object o = Live.isGame(f.getType()) ? f.get(host) : null;
                if (o == null) continue;
                for (Field g : all(o.getClass())) {
                    if (!List.class.isAssignableFrom(g.getType()) || g.get(o) == null) continue;
                    for (Object p : (List<?>) g.get(o)) if (base.isInstance(p) && name != null && name.equals(nameOf(p))) return p;
                }
            }
            return null;
        }

        private static void onServer(final Object host, final Runnable work) throws Exception {
            if (host instanceof Executor) {
                ((Executor) host).execute(work);
                return;
            }
            Class<?> c = host.getClass();
            while (!c.getName().equals(SERVER)) c = c.getSuperclass();
            for (Method m : c.getDeclaredMethods()) {
                if (Modifier.isStatic(m.getModifiers()) || m.getReturnType() == void.class || m.getParameterTypes().length != 1 || m.getParameterTypes()[0] != Runnable.class) continue;
                m.setAccessible(true);
                m.invoke(host, work);
                return;
            }
            // Before 1.8 the server has no queue for work, but it calls everything in a list once a tick: join it once.
            for (Method m : c.getDeclaredMethods()) {
                Class<?>[] p = m.getParameterTypes();
                if (Modifier.isStatic(m.getModifiers()) || p.length != 1 || !p[0].isInterface() || !Live.isGame(p[0]) || p[0].getMethods().length != 1 || p[0].getMethods()[0].getReturnType() != void.class
                        || p[0].getMethods()[0].getParameterTypes().length != 0) continue;
                final List<Field> lists = new ArrayList<>();
                for (Field f : all(host.getClass())) if (List.class.isAssignableFrom(f.getType())) lists.add(f);
                m.setAccessible(true);
                m.invoke(host, Proxy.newProxyInstance(p[0].getClassLoader(), p, (self, called, args) -> {
                    if (called.getDeclaringClass() == Object.class) return called.getName().equals("equals") ? (Object) (self == args[0]) : called.getName().equals("hashCode") ? (Object) 1 : "rml-ingame";
                    for (Field f : lists) if (f.get(host) != null) ((List<?>) f.get(host)).remove(self);
                    work.run();
                    return null;
                }));
                return;
            }
            throw new IOException("the server takes no work in this version");
        }
    }

    /** 1.13 to 1.20.4: as before, but the server sends each player the tree of the commands open to them. */
    private static final class Modern extends Middle {
        private final Field connection, tree;
        private final Method send;

        Modern(Class<?> c, Field own, Field player, Field inventory, List<Class<?>> classes, Field server, Field connection) throws Exception {
            super(c, own, player, inventory, classes, server);
            this.connection = connection;
            tree = dispatcher(connection.getType());
            // Since 1.19 commands have a packet of their own; this method answers false for those that must be signed.
            send = method(connection.getType(), boolean.class, String.class);
        }

        @Override public ItemData.Kind kind() { return ItemData.Kind.MODERN; }

        @Override public Boolean may(String command) throws Exception {
            Object d = tree.get(connection.get(me())), root = d == null ? null : d.getClass().getMethod("getRoot").invoke(d);
            if (root == null || ((java.util.Collection<?>) root.getClass().getMethod("getChildren").invoke(root)).isEmpty()) return null;
            return root.getClass().getMethod("getChild", String.class).invoke(root, command) != null;
        }

        @Override public Object session() throws Exception { return local() ? null : connection.get(me()); }

        @Override public void command(String line) throws Exception {
            if (send == null) super.command(line);
            else if (!(Boolean) send.invoke(connection.get(me()), line)) throw new IOException("the game did not send the command");
        }
    }
}
