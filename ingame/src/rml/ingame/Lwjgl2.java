package rml.ingame;

import java.lang.reflect.Field;
import java.util.ArrayDeque;

/** LWJGL 2: the game polls Keyboard.next()/Mouse.next(); while the menu is open the queues are drained every frame. */
final class Lwjgl2 extends Input {
    private static final String K = "input.Keyboard", M = "input.Mouse", D = "opengl.Display";
    volatile boolean wantGrab;
    volatile int frozenX, frozenY;

    final Queue keys = new Queue(K) {
        private Object event;

        @Override void open() throws Throwable {
            fields(Lw.cls("input.Keyboard$KeyEvent"), "key", "character", "state", "repeat");
            Field f = Lw.cls(K).getDeclaredField("current_event");
            f.setAccessible(true);
            event = f.get(null);
        }

        @Override Object target() { return event; }

        @Override boolean swallow(int[] e) throws Throwable {
            boolean down = e[2] != 0;
            boolean wasOpen = Hooks.open;
            boolean eat = e[0] == 0 ? Hooks.open : press(e[0], 0, down, e[3] != 0);
            if (wasOpen && Hooks.open && down && (e[0] == 0 || typing) && e[1] >= 32 && e[1] != 127) ui.type(e[1]);
            return eat;
        }
    };

    final Queue mouse = new Queue(M) {
        @Override void open() throws Throwable {
            fields(Lw.cls(M), "eventButton", "eventState", "event_dx", "event_dy", "event_dwheel", "event_x", "event_y");
        }

        @Override Object target() { return null; }

        @Override boolean swallow(int[] e) throws Throwable {
            if (Hooks.open) point(Lw.num(D, "getHeight"));
            if (Hooks.open && e[4] != 0) ui.wheel(Integer.signum(e[4]));
            if (e[0] < 0) return Hooks.open;
            return press(Keys.MOUSE + e[0], 0, e[1] != 0, false);
        }
    };

    Lwjgl2() { super(Keys.LWJGL2); }

    private Field polled;

    /**
     * The position as the window system gave it. While the game believes that the mouse is grabbed, LWJGL believes it
     * too and adds positions up as if they were movements, both in events and in getX().
     */
    private void point(int h) throws Throwable {
        if (polled == null) {
            polled = Lw.cls(M).getDeclaredField("coord_buffer");
            polled.setAccessible(true);
        }
        java.nio.IntBuffer b = (java.nio.IntBuffer) polled.get(null);
        if (b != null) ui.mouse(b.get(0), h - 1 - b.get(1));
    }

    void frame() throws Throwable {
        keys.drain();
        mouse.drain();
        if (!Hooks.open) return;
        int h = Lw.num(D, "getHeight");
        point(h);
        Gl.draw(ui, Lw.num(D, "getWidth"), h);
    }

    @Override void sendRelease(int id, int scan) throws Throwable {
        if (id >= Keys.MOUSE) mouse.pending.add(new int[] {id - Keys.MOUSE, 0, 0, 0, 0, Lw.num(M, "getX"), Lw.num(M, "getY")});
        else keys.pending.add(new int[] {id, 0, 0, 0});
    }

    @Override String paste() {
        try {
            return (String) Lw.call("Sys", "getClipboard");
        } catch (Throwable t) {
            Hooks.debug("no clipboard: " + t);
            return null;
        }
    }

    /** LWJGL 2 can only read the clipboard; the game writes it with AWT as well. */
    @Override void copy(String text) {
        try {
            java.awt.datatransfer.StringSelection s = new java.awt.datatransfer.StringSelection(text);
            java.awt.Toolkit.getDefaultToolkit().getSystemClipboard().setContents(s, s);
        } catch (Throwable t) {
            Hooks.debug("no clipboard: " + t);
        }
    }

    @Override void grab() throws Throwable {
        frozenX = Lw.num(M, "getX");
        frozenY = Lw.num(M, "getY");
        wantGrab = Lw.is(M, "isGrabbed");
        int w = Lw.num(D, "getWidth"), h = Lw.num(D, "getHeight");
        if (wantGrab) {
            Lw.call(M, "setGrabbed", false);
            Lw.call(M, "setCursorPosition", w / 2, h / 2);
        }
        ui.mouse(wantGrab ? w / 2 : frozenX, wantGrab ? h / 2 : h - 1 - frozenY);
    }

    @Override void release() throws Throwable {
        if (wantGrab) Lw.call(M, "setGrabbed", true);
        // Movement made behind the menu must not turn the camera.
        Lw.call(M, "getDX");
        Lw.call(M, "getDY");
        Lw.call(M, "getDWheel");
    }

    /** One LWJGL event queue, with our own events (synthetic releases, events read too early) delivered in order. */
    abstract static class Queue {
        final ArrayDeque<int[]> pending = new ArrayDeque<>();
        private final String cls;
        private Field[] fields;

        Queue(String cls) { this.cls = cls; }

        abstract void open() throws Throwable;
        abstract Object target();
        abstract boolean swallow(int[] event) throws Throwable;

        void fields(Class<?> c, String... names) throws Throwable {
            Field[] f = new Field[names.length];
            for (int i = 0; i < f.length; i++) {
                f[i] = c.getDeclaredField(names[i]);
                f[i].setAccessible(true);
            }
            fields = f;
        }

        private int[] read() throws Throwable {
            if (fields == null) open();
            int[] e = new int[fields.length];
            for (int i = 0; i < e.length; i++) {
                Object v = fields[i].get(target());
                e[i] = v instanceof Boolean ? ((Boolean) v ? 1 : 0) : ((Number) v).intValue();
            }
            return e;
        }

        private void write(int[] e) throws Throwable {
            if (fields == null) open();
            for (int i = 0; i < e.length; i++) {
                if (fields[i].getType() == boolean.class) fields[i].setBoolean(target(), e[i] != 0);
                else fields[i].setInt(target(), e[i]);
            }
        }

        /** The game asked for the next event and LWJGL answered {@code got}. */
        final boolean next(boolean got) throws Throwable {
            while (got) {
                int[] e = read();
                if (!swallow(e)) {
                    if (pending.isEmpty()) return true;
                    pending.add(e);
                    break;
                }
                got = Lw.is(cls, "next");
            }
            int[] e = pending.poll();
            if (e == null) return false;
            write(e);
            return true;
        }

        final void drain() throws Throwable {
            if (!Lw.is(cls, "isCreated")) return;
            while (Lw.is(cls, "next")) {
                int[] e = read();
                if (!swallow(e)) pending.add(e);
            }
        }
    }
}
