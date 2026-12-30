package rml.ingame;

import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/**
 * Translates between the game's tag objects and {@link Snbt} values. The tag classes are recognised by what they keep:
 * one byte, short, ..., a String, a List or a Map; they are the relatives of the compound that its code mentions.
 */
final class Tags {
    /** Type numbers of the file format, which lists store. */
    private static final Class<?>[] KEEPS = {null, byte.class, short.class, int.class, long.class, float.class, double.class, byte[].class, String.class, List.class, Map.class, int[].class, long[].class};
    private static final String LETTERS = "?bsilfd";

    private final Class<?>[] types = new Class<?>[KEEPS.length];
    private final Field[] values = new Field[KEEPS.length];
    /** Up to 1.6 every tag knows its own name. */
    private Field name;
    private Field listType;

    Tags(Class<?> compound, Iterable<Class<?>> loaded) throws IOException {
        Class<?> base = compound.getSuperclass() != Object.class ? compound.getSuperclass() : compound.getInterfaces().length > 0 ? compound.getInterfaces()[0] : null;
        if (base == null) throw new IOException("the tag classes have no common type");
        Set<Class<?>> all = new HashSet<>();
        for (Class<?> c : loaded) if (base.isAssignableFrom(c)) all.add(c);
        for (String n : mentioned(compound)) {
            try {
                Class<?> c = Class.forName(n.replace('/', '.'), false, compound.getClassLoader());
                if (base.isAssignableFrom(c)) all.add(c);
            } catch (ClassNotFoundException | LinkageError e) {
                // Not a tag.
            }
        }
        for (Field f : Adapter.fields(base)) if (f.getType() == String.class) name = f;
        for (Class<?> c : all) {
            if (c.isInterface() || Modifier.isAbstract(c.getModifiers())) continue;
            int found = 0;
            for (Field f : Adapter.fields(c)) {
                int t = 0;
                for (int i = 1; i < KEEPS.length; i++) if (f.getType() == KEEPS[i]) t = i;
                // The list also keeps the type of its elements.
                if (t == 0 || found == 9) continue;
                found = t;
                values[t] = f;
            }
            if (found != 0) types[found] = c;
        }
        if (types[10] != compound || types[9] == null || types[8] == null || types[1] == null || types[2] == null) throw new IOException("the tag classes were not all found");
        for (Field f : Adapter.fields(types[9])) if (f.getType() == byte.class) listType = f;
    }

    private static Set<String> mentioned(Class<?> c) throws IOException {
        final Set<String> out = new TreeSet<>();
        InputStream in = c.getClassLoader().getResourceAsStream(c.getName().replace('.', '/') + ".class");
        if (in == null) return out;
        try (InputStream i = in) {
            new ClassReader(i).accept(new ClassVisitor(Opcodes.ASM9) {
                @Override public MethodVisitor visitMethod(int access, String n, String d, String sig, String[] ex) {
                    return new MethodVisitor(Opcodes.ASM9) {
                        @Override public void visitTypeInsn(int op, String t) { if (t.charAt(0) != '[') out.add(t); }
                        @Override public void visitMethodInsn(int op, String owner, String n, String d, boolean itf) { if (owner.charAt(0) != '[') out.add(owner); }
                    };
                }
            }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        }
        return out;
    }

    Object compound() throws ReflectiveOperationException { return empty(types[10]); }

    private static Object empty(Class<?> c) throws ReflectiveOperationException {
        for (Constructor<?> k : c.getDeclaredConstructors()) {
            Class<?>[] p = k.getParameterTypes();
            if (p.length > 1 || p.length == 1 && p[0] != String.class) continue;
            k.setAccessible(true);
            return p.length == 0 ? k.newInstance() : k.newInstance("");
        }
        throw new NoSuchMethodException(c + " cannot be made empty");
    }

    // From the game

    Object read(Object tag) throws ReflectiveOperationException {
        int t = 0;
        for (int i = 1; i < types.length; i++) if (types[i] != null && types[i].isInstance(tag)) t = i;
        if (t == 0) throw new ReflectiveOperationException("unknown tag " + tag.getClass());
        Object v = values[t].get(tag);
        if (t <= 6) return new Snbt.Num(v.toString(), LETTERS.charAt(t));
        if (t == 8) return v;
        if (t == 9) {
            List<Object> l = new ArrayList<>();
            for (Object o : (List<?>) v) l.add(read(o));
            return l;
        }
        if (t == 10) {
            Map<String, Object> m = new LinkedHashMap<>();
            Map<?, ?> from = (Map<?, ?>) v;
            // The game's map has no order; the parts of a stack come first, the rest by name.
            Set<String> keys = new java.util.LinkedHashSet<>();
            for (String k : new String[] {"id", "Count", "count", "Damage", "tag", "components"}) if (from.containsKey(k)) keys.add(k);
            for (Object k : from.keySet()) if (!(k instanceof String)) throw new ReflectiveOperationException("a tag without a name");
            for (Object k : new TreeSet<Object>(from.keySet())) keys.add((String) k);
            for (String k : keys) m.put(k, read(from.get(k)));
            return m;
        }
        char c = t == 7 ? 'b' : t == 11 ? 'i' : 'l';
        List<Snbt.Num> l = new ArrayList<>();
        for (int i = 0; i < java.lang.reflect.Array.getLength(v); i++) l.add(new Snbt.Num(java.lang.reflect.Array.getLong(v, i), c));
        return new Snbt.Arr(c, l);
    }

    // To the game

    private static int type(Object v) {
        if (v instanceof Snbt.Num) return LETTERS.indexOf(((Snbt.Num) v).type);
        if (v instanceof Snbt.Arr) return ((Snbt.Arr) v).type == 'b' ? 7 : ((Snbt.Arr) v).type == 'i' ? 11 : 12;
        return v instanceof String ? 8 : v instanceof List ? 9 : 10;
    }

    Object write(Object v) throws ReflectiveOperationException, ItemData.Problem { return write("", v); }

    private Object write(String key, Object v) throws ReflectiveOperationException, ItemData.Problem {
        int t = type(v);
        if (types[t] == null) throw new ItemData.Problem("This version has no such data type: " + key, "В этой версии нет такого типа данных: " + key);
        Object tag;
        if (t == 9 || t == 10) {
            tag = empty(types[t]);
            Object in = values[t].get(tag);
            if (t == 10) {
                @SuppressWarnings("unchecked") Map<Object, Object> to = (Map<Object, Object>) in;
                for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) to.put(e.getKey(), write((String) e.getKey(), e.getValue()));
            } else {
                @SuppressWarnings("unchecked") List<Object> to = (List<Object>) in;
                for (Object o : (List<?>) v) to.add(write("", o));
                if (listType != null && !to.isEmpty()) listType.setByte(tag, (byte) type(((List<?>) v).get(0)));
            }
        } else {
            tag = make(types[t], KEEPS[t], values[t], plain(v, t));
        }
        if (name != null) name.set(tag, key);
        return tag;
    }

    private static Object plain(Object v, int t) {
        if (t == 8) return v;
        if (t > 6) {
            List<Snbt.Num> l = ((Snbt.Arr) v).values;
            Object a = java.lang.reflect.Array.newInstance(KEEPS[t].getComponentType(), l.size());
            for (int i = 0; i < l.size(); i++) {
                if (t == 7) ((byte[]) a)[i] = (byte) l.get(i).whole();
                else if (t == 11) ((int[]) a)[i] = (int) l.get(i).whole();
                else ((long[]) a)[i] = l.get(i).whole();
            }
            return a;
        }
        String s = ((Snbt.Num) v).text;
        switch (t) {
            case 1: return Byte.valueOf(s);
            case 2: return Short.valueOf(s);
            case 3: return Integer.valueOf(s);
            case 4: return Long.valueOf(s);
            case 5: return Float.valueOf(s);
            default: return Double.valueOf(s);
        }
    }

    private static Object make(Class<?> c, Class<?> keeps, Field f, Object v) throws ReflectiveOperationException {
        Object tag = null;
        for (Constructor<?> k : c.getDeclaredConstructors()) {
            Class<?>[] p = k.getParameterTypes();
            boolean one = p.length == 1 && p[0] == keeps, two = p.length == 2 && p[0] == String.class && p[1] == keeps;
            if (!one && !two) continue;
            k.setAccessible(true);
            tag = one ? k.newInstance(v) : k.newInstance("", v);
        }
        if (tag == null) {
            tag = empty(c);
            f.set(tag, v);
        }
        return tag;
    }
}
