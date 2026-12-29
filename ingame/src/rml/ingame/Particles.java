package rml.ingame;

import java.io.InputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/**
 * Shows particles in front of the player, in the client's world only: nothing goes to the server. The world's method
 * is found by its shape: (String, 6 doubles) before 1.8, (enum, 6 doubles, int[]) up to 1.12, (ParticleOptions,
 * 6 doubles) since 1.13, where the particles themselves are read from the class that registers them. Anything that
 * fails turns the preview off. Everything but the reading of classes is for the game's thread.
 */
final class Particles {
    private static final int FLAT = Version.of(1, 13, 0), V8 = Version.of(1, 8, 0);

    private static boolean broken, looking;
    /** Since 1.13: the particle's name and its object. */
    private static volatile Map<String, Object> named;
    private static final Map<Class<?>, Method> methods = new HashMap<>();
    private static final Random random = new Random();

    /** Where the particles of one preview go. */
    static final class Shot {
        private final Object world, particle;
        private final Method method;
        private final double[] at;
        private final double spread, speed;
        private final int count;

        private Shot(Object world, Method method, Object particle, double[] at, int count, double spread, double speed) {
            this.world = world;
            this.method = method;
            this.particle = particle;
            this.at = at;
            this.count = count;
            this.spread = spread;
            this.speed = speed;
        }

        void burst() {
            if (broken) return;
            try {
                for (int i = 0; i < count; i++) {
                    Object[] a = new Object[method.getParameterTypes().length];
                    a[0] = particle;
                    for (int k = 0; k < 3; k++) {
                        a[1 + k] = at[k] + random.nextGaussian() * spread;
                        a[4 + k] = random.nextGaussian() * speed;
                    }
                    if (a.length == 8) a[7] = new int[0];
                    method.invoke(world, a);
                }
            } catch (Throwable t) {
                fail(t);
            }
        }
    }

    private static void fail(Throwable t) {
        broken = true;
        System.err.println("[rml-ingame] particles cannot be shown in this version: " + t);
        if (Hooks.debug) t.printStackTrace();
    }

    /**
     * In Alpha the world takes the call and nothing is seen (tried with a1.2.6), so the preview is off there. Alpha
     * and Beta have one version number: told apart by the game's archive or the launch arguments.
     */
    static boolean unseen() {
        return alpha(System.getProperty("sun.java.command", ""), System.getProperty("java.class.path", ""));
    }

    static boolean alpha(String command, String classPath) {
        return command.matches("(?s).*--version a\\d.*") || classPath.matches("(?s).*[/\\\\]a1\\.[0-9][^/\\\\]*\\.jar.*");
    }

    /** Whether a preview can be offered now; the first calls of a new version start the reading it needs. */
    static boolean ready(GameState game) {
        if (broken || !(game instanceof Adapter)) return false;
        int v = Version.running();
        if (v < 0) return false;
        if (v >= FLAT && named == null) {
            if (!looking) read();
            return false;
        }
        return true;
    }

    /** @return null if this cannot be done, after which nothing is offered any more */
    static Shot aim(GameState game, String name, int count, double spread, double speed) {
        try {
            int v = Version.running();
            Object me = ((Adapter) game).me();
            double[] feet = game.position();
            double[] look = look(me);
            if (me == null || feet == null || look == null) throw new IllegalStateException("no player");
            Object particle = v >= FLAT ? named.get(name.substring(name.indexOf(':') + 1)) : null;
            if (v >= FLAT && particle == null) return null;
            // Up to 1.12 these take numbers naming a block or an item, which there are none to give.
            if (v >= V8 && v < FLAT && name.matches("(iconcrack|blockcrack|blockdust|fallingdust).*")) return null;
            double yaw = Math.toRadians(look[0]), pitch = Math.toRadians(look[1]), far = 2.5;
            double[] at = {feet[0] - Math.sin(yaw) * Math.cos(pitch) * far, feet[1] + 1.62 - Math.sin(pitch) * far, feet[2] + Math.cos(yaw) * Math.cos(pitch) * far};
            for (Object holder : new Object[] {me, ((Adapter) game).mc()}) {
                for (Field f : Adapter.all(holder.getClass())) {
                    if (!Live.isGame(f.getType())) continue;
                    Object world = f.get(holder);
                    if (world == null) continue;
                    Method m = method(world.getClass(), v, particle);
                    if (m == null) continue;
                    Object what = v >= FLAT ? particle : v >= V8 ? constant(m.getParameterTypes()[0], name) : name;
                    if (what == null) return null;
                    Hooks.debug("particles " + name + " by " + m + " at " + (int) at[0] + " " + (int) at[1] + " " + (int) at[2] + " look " + (int) look[0] + " " + (int) look[1]);
                    return new Shot(world, m, what, at, count, spread, speed);
                }
            }
            throw new IllegalStateException("the world's method was not found");
        } catch (Throwable t) {
            fail(t);
            return null;
        }
    }

    private static Method method(Class<?> c, int v, Object particle) {
        if (methods.containsKey(c)) return methods.get(c);
        Method found = null;
        for (Class<?> k = c; found == null && k != null && Live.isGame(k); k = k.getSuperclass()) {
            Method[] declared;
            try {
                declared = k.getDeclaredMethods();
            } catch (LinkageError e) {
                break;
            }
            for (Method m : declared) {
                if (Modifier.isStatic(m.getModifiers()) || m.getReturnType() != void.class) continue;
                if (!shaped(m.getParameterTypes(), v, particle)) continue;
                m.setAccessible(true);
                found = m;
                break;
            }
        }
        methods.put(c, found);
        return found;
    }

    static boolean shaped(Class<?>[] p, int v, Object particle) {
        boolean old = v >= V8 && v < FLAT;
        if (p.length != (old ? 8 : 7)) return false;
        for (int i = 1; i < 7; i++) if (p[i] != double.class) return false;
        if (old) return p[0].isEnum() && p[7] == int[].class;
        return v < V8 ? p[0] == String.class : p[0].isInterface() && p[0].isInstance(particle);
    }

    /** The enum's constant that carries this name, as 1.8 to 1.12 write it in commands. */
    private static Object constant(Class<?> type, String name) throws ReflectiveOperationException {
        for (Object o : type.getEnumConstants()) {
            for (Field f : Adapter.fields(type)) if (f.getType() == String.class && name.equals(f.get(o))) return o;
        }
        return null;
    }

    /** Yaw and pitch: the four floats in a row (with the ones before) of the class all entities come from. */
    private static double[] look(Object me) throws ReflectiveOperationException {
        Class<?> entity = me.getClass();
        while (entity.getSuperclass() != null && Live.isGame(entity.getSuperclass())) entity = entity.getSuperclass();
        List<Field> run = new ArrayList<>();
        for (Field f : Adapter.fields(entity)) {
            if (f.getType() == float.class) run.add(f);
            else run.clear();
            if (run.size() == 4) {
                float yaw = run.get(0).getFloat(me), pitch = run.get(1).getFloat(me);
                return Math.abs(pitch) <= 90.5f && !Float.isNaN(yaw) ? new double[] {yaw, pitch} : null;
            }
        }
        return null;
    }

    private static void read() {
        looking = true;
        Thread t = new Thread(() -> {
            try {
                Map<String, Object> m = registered();
                if (m == null) throw new IllegalStateException("the particle types were not found");
                Hooks.debug("particles known: " + m.size());
                named = m;
            } catch (Throwable e) {
                fail(e);
            }
        }, "rml-ingame particles");
        t.setDaemon(true);
        t.start();
    }

    private static Map<String, Object> registered() throws Exception {
        ClassLoader loader = Live.loader();
        for (Class<?> c : Live.inst.getAllLoadedClasses()) {
            if (c.getClassLoader() != loader || !Live.named(c)) continue;
            Field[] all;
            try {
                all = c.getDeclaredFields();
            } catch (LinkageError e) {
                continue;
            }
            int statics = 0;
            for (Field f : all) if (Modifier.isStatic(f.getModifiers()) && !f.getType().isPrimitive()) statics++;
            if (statics < 30) continue;
            Map<String, String> names;
            try (InputStream in = loader.getResourceAsStream(c.getName().replace('.', '/') + ".class")) {
                if (in == null) continue;
                names = names(new ClassReader(in));
            }
            if (!names.containsValue("flame") || !names.containsValue("happy_villager") || !names.containsValue("angry_villager")) continue;
            Map<String, Object> m = new HashMap<>();
            for (Field f : all) {
                String name = names.get(f.getName());
                if (name == null || !Modifier.isStatic(f.getModifiers())) continue;
                f.setAccessible(true);
                Object value = f.get(null);
                if (value != null) m.put(name, value);
            }
            showable(m, all, names);
            return m;
        }
        return null;
    }

    /**
     * A registered type is not always a particle: dust, blocks and items need parameters. Where the game has a ready
     * one of the type's own class (dust has its red one), that is shown; the rest are left out, as a preview of them
     * would fail in the game's code and turn the preview off for all.
     */
    private static void showable(Map<String, Object> m, Field[] all, Map<String, String> names) throws ReflectiveOperationException {
        Class<?>[] particle = m.get("flame").getClass().getInterfaces();
        for (Field f : all) {
            String name = names.get(f.getName());
            if (name == null || !(f.getGenericType() instanceof ParameterizedType)) continue;
            Type of = ((ParameterizedType) f.getGenericType()).getActualTypeArguments()[0];
            if (!(of instanceof Class) || fits(m.get(name), particle)) continue;
            for (Field ready : ((Class<?>) of).getDeclaredFields()) {
                if (!Modifier.isStatic(ready.getModifiers()) || ready.getType() != of) continue;
                ready.setAccessible(true);
                m.put(name, ready.get(null));
                break;
            }
        }
        m.values().removeIf(v -> !fits(v, particle));
    }

    private static boolean fits(Object o, Class<?>[] interfaces) {
        for (Class<?> i : interfaces) if (i.isInstance(o)) return true;
        return false;
    }

    /** Static field to the first string loaded on the way to it, from the class's initializer. */
    static Map<String, String> names(ClassReader r) {
        final Map<String, String> out = new HashMap<>();
        r.accept(new ClassVisitor(Opcodes.ASM9) {
            @Override public MethodVisitor visitMethod(int access, String name, String desc, String signature, String[] thrown) {
                if (!name.equals("<clinit>")) return null;
                return new MethodVisitor(Opcodes.ASM9) {
                    private String first;

                    @Override public void visitLdcInsn(Object value) {
                        if (first == null && value instanceof String) first = (String) value;
                    }

                    @Override public void visitFieldInsn(int op, String owner, String field, String type) {
                        if (op != Opcodes.PUTSTATIC) return;
                        if (first != null) out.put(field, first);
                        first = null;
                    }
                };
            }
        }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        return out;
    }
}
