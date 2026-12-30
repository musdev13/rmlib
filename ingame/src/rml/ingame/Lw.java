package rml.ingame;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.IntBuffer;
import java.util.HashMap;
import java.util.Map;

/** Reflective calls of static LWJGL methods, resolved in the loader that defined LWJGL. */
final class Lw {
    private static final Map<String, Method> CACHE = new HashMap<>();

    private Lw() {}

    static Class<?> cls(String name) throws ClassNotFoundException {
        return Class.forName("org.lwjgl." + name, true, Hooks.lwjgl);
    }

    static synchronized Object call(String cls, String name, Object... args) throws Throwable {
        StringBuilder key = new StringBuilder(cls).append('.').append(name);
        for (Object a : args) key.append(a.getClass().getName());
        Method m = CACHE.get(key.toString());
        if (m == null) {
            Class<?>[] types = new Class<?>[args.length];
            for (int i = 0; i < args.length; i++) types[i] = type(args[i]);
            m = cls(cls).getMethod(name, types);
            CACHE.put(key.toString(), m);
        }
        try {
            return m.invoke(null, args);
        } catch (InvocationTargetException e) {
            throw e.getCause();
        }
    }

    /** Calls a public no-argument method of an LWJGL object. */
    static Object on(Object o, String name) throws Throwable {
        String key = o.getClass().getName() + '#' + name;
        Method m;
        synchronized (Lw.class) {
            m = CACHE.get(key);
            if (m == null) CACHE.put(key, m = o.getClass().getMethod(name));
        }
        return m.invoke(o);
    }

    static int num(String cls, String name, Object... args) throws Throwable {
        return ((Number) call(cls, name, args)).intValue();
    }

    static boolean is(String cls, String name, Object... args) throws Throwable {
        return (Boolean) call(cls, name, args);
    }

    private static Class<?> type(Object o) {
        if (o instanceof Integer) return int.class;
        if (o instanceof Long) return long.class;
        if (o instanceof Float) return float.class;
        if (o instanceof Double) return double.class;
        if (o instanceof Boolean) return boolean.class;
        if (o instanceof ByteBuffer) return ByteBuffer.class;
        if (o instanceof IntBuffer) return IntBuffer.class;
        if (o instanceof String) return CharSequence.class;
        return o.getClass();
    }
}
