package rml.ingame;

import java.io.IOException;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;

/**
 * Item stacks of 1.20.5 and later, read and made by the game's own codec into its tags. The names of the serialization
 * library are not obfuscated; the game's parts are found by their relation to it. The registries are those of the
 * player's world: the client's stacks and the integrated server's are not interchangeable.
 */
final class ItemCodec {
    private final Class<?> stack;
    private final Method parse, encode, result;
    private final Object nbt;
    private final List<Object> codecs = new ArrayList<>();
    private final List<Method> contexts = new ArrayList<>();
    /** The tag class that keeps named tags, and the empty stack. */
    final Class<?> compound;
    final Object empty;
    /** By identity: the client's and the server's player are equal to each other by the entity's number. */
    private final Map<Object, Object[]> known = new IdentityHashMap<>();

    ItemCodec(Class<?> stack, List<Class<?>> classes) throws Exception {
        this.stack = stack;
        loaded = classes;
        ClassLoader l = stack.getClassLoader();
        Class<?> codec = Class.forName("com.mojang.serialization.Codec", false, l);
        Class<?> ops = Class.forName("com.mojang.serialization.DynamicOps", false, l);
        parse = codec.getMethod("parse", ops, Object.class);
        encode = codec.getMethod("encodeStart", ops, Object.class);
        result = Class.forName("com.mojang.serialization.DataResult", false, l).getMethod("result");
        Object none = null, tags = null;
        for (Field f : stack.getDeclaredFields()) {
            if (!Modifier.isStatic(f.getModifiers()) || f.getType() != stack && f.getType() != codec) continue;
            f.setAccessible(true);
            if (f.getType() == stack) none = f.get(null);
            else codecs.add(f.get(null));
        }
        for (Class<?> c : classes) {
            if (c.isInterface()) {
                for (Method m : c.getDeclaredMethods()) {
                    if (!Modifier.isStatic(m.getModifiers()) && m.getParameterTypes().length == 1 && m.getParameterTypes()[0] == ops && ops.isAssignableFrom(m.getReturnType())) contexts.add(m);
                }
            } else if (tags == null && ops.isAssignableFrom(c)) {
                // The ops of the game's tags: one object, without state.
                Field own = null;
                int state = 0;
                for (Field f : c.getDeclaredFields()) {
                    if (!Modifier.isStatic(f.getModifiers())) state++;
                    else if (f.getType() == c) own = f;
                }
                if (own == null || state != 0) continue;
                own.setAccessible(true);
                tags = own.get(null);
            }
        }
        if (none == null || codecs.isEmpty() || tags == null || contexts.isEmpty()) throw new IOException("item components cannot be read in this version");
        empty = none;
        nbt = tags;
        compound = ops.getMethod("emptyMap").invoke(nbt).getClass();
    }

    private Object unwrap(Object data) throws ReflectiveOperationException {
        Object o = ((Optional<?>) result.invoke(data)).orElse(null);
        if (o == null) throw new InvocationTargetException(new IllegalArgumentException(String.valueOf(data)));
        return o;
    }

    /** The codec and the registry ops that work for this player's world, tried on a stack of five diamonds. */
    private Object[] of(Object player) throws Exception {
        Object[] found = known.get(player);
        if (found != null) return found;
        Object five = sample();
        for (Field f : Adapter.all(player.getClass())) {
            Object o = Live.isGame(f.getType()) ? f.get(player) : null;
            if (o == null) continue;
            for (Method m : o.getClass().getMethods()) {
                if (m.getParameterTypes().length != 0 || Modifier.isStatic(m.getModifiers())) continue;
                for (Method context : contexts) {
                    if (!context.getDeclaringClass().isAssignableFrom(m.getReturnType())) continue;
                    m.setAccessible(true);
                    context.setAccessible(true);
                    Object registries = m.invoke(o);
                    if (registries == null) continue;
                    Object with = context.invoke(registries, nbt);
                    for (Object c : codecs) {
                        try {
                            Object s = unwrap(parse.invoke(c, with, five));
                            // Not the codec of a single item, and one that takes the empty stack too.
                            Object back = unwrap(encode.invoke(c, with, s));
                            unwrap(encode.invoke(c, with, empty));
                            if (stack.isInstance(s) && String.valueOf(back).contains("count:5")) {
                                found = new Object[] {c, with};
                                if (known.size() > 8) known.clear();
                                known.put(player, found);
                                return found;
                            }
                        } catch (InvocationTargetException e) {
                            // Another codec.
                        }
                    }
                }
            }
        }
        throw new IOException("the codec of item stacks was not found");
    }

    private Object sample;

    private Object sample() throws Exception {
        if (sample == null) {
            Map<String, Object> m = ItemData.create(ItemData.Kind.COMPONENT, "minecraft:diamond");
            m.put("count", new Snbt.Num(5, 'i'));
            sample = new Tags(compound, loaded).write(m);
        }
        return sample;
    }

    private Iterable<Class<?>> loaded;

    Object decode(Object player, Object tag) throws Exception {
        Object[] c = of(player);
        return unwrap(parse.invoke(c[0], c[1], tag));
    }

    Object encode(Object player, Object s) throws Exception {
        Object[] c = of(player);
        return unwrap(encode.invoke(c[0], c[1], s));
    }
}
