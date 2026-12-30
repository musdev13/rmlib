package rml.ingame;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;

/** What else is found by shape or behaviour: where the player stands, the clock of an old world, a server's address. */
final class Probe {
    private Probe() {}

    private static List<Field> fields(Class<?> c, Class<?> type) {
        List<Field> l = new ArrayList<>();
        for (Field f : Adapter.fields(c)) if (type == null || f.getType() == type) l.add(f);
        return l;
    }

    /**
     * The feet of an entity, from its bounding box: an object of six numbers, lowest corner and highest, about 0.6 wide
     * and as high as a player. Every version has one, whatever it does with the position itself.
     */
    static double[] position(Object player) throws ReflectiveOperationException {
        for (Field f : Adapter.all(player.getClass())) {
            if (!Live.isGame(f.getType())) continue;
            Object box = f.get(player);
            if (box == null) continue;
            List<Field> d = fields(box.getClass(), double.class);
            if (d.size() < 6) continue;
            double[] n = new double[6];
            for (int i = 0; i < 6; i++) n[i] = d.get(i).getDouble(box);
            double wide = n[3] - n[0], high = n[4] - n[1], deep = n[5] - n[2];
            if (wide > 0.55 && wide < 0.65 && Math.abs(deep - wide) < 1e-4 && high > 0.15 && high < 2) return new double[] {(n[0] + n[3]) / 2, n[1], (n[2] + n[5]) / 2};
        }
        return null;
    }

    /** The one long near the game that counts ticks, 20 a second: the time of an old world. */
    static final class Clock {
        private final List<Object[]> seen = new ArrayList<>();
        private long since;
        private Object root;
        /** Null while looking. */
        Boolean found;
        private Object owner;
        private Field time;

        /** To be called while the world runs; decides after most of a second. */
        void look(Object game) throws ReflectiveOperationException {
            long now = System.currentTimeMillis();
            if (found != null && game == root) return;
            if (root != game || since == 0 || now - since > 5000) {
                root = game;
                since = now;
                found = null;
                seen.clear();
                Map<Object, Object> done = new IdentityHashMap<>();
                collect(game, 2, done);
                return;
            }
            if (now - since < 700) return;
            double ticks = (now - since) / 50.0;
            List<Object[]> counting = new ArrayList<>();
            for (Object[] s : seen) {
                long by = ((Field) s[1]).getLong(s[0]) - (Long) s[2];
                if (by > ticks * 0.6 && by < ticks * 1.4) counting.add(s);
            }
            // None or several: the world may be paused, or this is not the way to find it. Looked for again later.
            if (counting.size() != 1) {
                found = counting.isEmpty() ? null : Boolean.FALSE;
                since = 0;
                return;
            }
            owner = counting.get(0)[0];
            time = (Field) counting.get(0)[1];
            found = Boolean.TRUE;
            Hooks.debug("world: the clock is " + time);
        }

        private void collect(Object o, int depth, Map<Object, Object> done) throws ReflectiveOperationException {
            if (o == null || done.put(o, o) != null) return;
            for (Field f : Adapter.all(o.getClass())) {
                if (f.getType() == long.class && !Modifier.isFinal(f.getModifiers())) seen.add(new Object[] {o, f, f.getLong(o)});
                else if (depth > 0 && Live.isGame(f.getType())) collect(f.get(o), depth - 1, done);
            }
        }

        /** Sets the time of day, keeping the day. */
        void set(long ofDay) throws ReflectiveOperationException {
            long now = time.getLong(owner);
            time.setLong(owner, now - Math.floorMod(now, 24000L) + ofDay);
        }
    }

    /** The address a connection goes to, from the socket or channel it holds, at most three objects away; or null. */
    static String address(Object connection) {
        return address(connection, 3, new IdentityHashMap<>());
    }

    private static String address(Object o, int depth, Map<Object, Object> done) {
        if (o == null || depth < 0 || done.put(o, o) != null) return null;
        try {
            Object a = null;
            if (o instanceof java.net.Socket) a = ((java.net.Socket) o).getRemoteSocketAddress();
            else if (!Live.isGame(o.getClass())) {
                for (Class<?> i = o.getClass(); i != null && a == null; i = i.getSuperclass()) for (Class<?> x : i.getInterfaces()) {
                    if (!x.getName().startsWith("io.netty.channel.")) continue;
                    Method m = Class.forName("io.netty.channel.Channel", false, o.getClass().getClassLoader()).getMethod("remoteAddress");
                    if (m.getDeclaringClass().isInstance(o)) a = m.invoke(o);
                    break;
                }
            }
            if (a instanceof InetSocketAddress) return ((InetSocketAddress) a).getHostString() + ":" + ((InetSocketAddress) a).getPort();
            if (!Live.isGame(o.getClass())) return null;
            for (Field f : Adapter.all(o.getClass())) {
                if (f.getType().isPrimitive() || f.getType().isArray()) continue;
                String found = address(f.get(o), depth - 1, done);
                if (found != null) return found;
            }
        } catch (ReflectiveOperationException | RuntimeException e) {
            // Not this way.
        }
        return null;
    }
}
