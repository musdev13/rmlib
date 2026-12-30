package rml.ingame;

/** Everything the patched LWJGL calls. No hook may throw: the first failure logs once and turns the agent off. */
public final class Hooks {
    static volatile boolean dead, debug, open;
    static volatile ClassLoader lwjgl;
    /** Set while the agent itself calls LWJGL, so that its own calls are not filtered. */
    private static final ThreadLocal<Boolean> INNER = new ThreadLocal<>();
    static final Lwjgl2 L2 = new Lwjgl2();
    static final Glfw L3 = new Glfw();
    static final Sdl SDL = new Sdl();
    /** Whether an OpenGL frame was ever shown; without one (Vulkan) the menu could not be seen and must not open. */
    static volatile boolean drawable;

    private Hooks() {}

    static void debug(String s) {
        if (debug) System.err.println("[rml-ingame] " + s);
    }

    static synchronized void fail(String where, Throwable t) {
        if (dead) return;
        dead = true;
        System.err.println("[rml-ingame] disabled, the game goes on without the menu; failed at " + where);
        t.printStackTrace();
        if (Input.current != null && open) {
            open = false;
            boolean was = enter();
            try {
                Input.current.release();
            } catch (Throwable ignored) {
                // Already reported the first failure.
            } finally {
                leave(was);
            }
        }
    }

    private static boolean skip() {
        return dead || INNER.get() != null;
    }

    private static boolean enter() {
        boolean was = INNER.get() != null;
        INNER.set(true);
        return was;
    }

    private static void leave(boolean was) {
        if (!was) INNER.remove();
    }

    interface Body { boolean run() throws Throwable; }

    /** Runs a hook body with the agent's own LWJGL calls unfiltered; on failure answers {@code other}. */
    private static boolean guard(String where, boolean other, Body b) {
        boolean was = enter();
        try {
            return b.run();
        } catch (Throwable t) {
            fail(where, t);
            return other;
        } finally {
            leave(was);
        }
    }

    // LWJGL 2
    public static void swap2() {
        drawable = true;
        if (skip() || !open) return;
        guard("swap", false, () -> { L2.frame(); return true; });
    }

    public static boolean keyNext(boolean r) { return skip() ? r : guard("keyboard", r, () -> L2.keys.next(r)); }
    public static boolean mouseNext(boolean r) { return skip() ? r : guard("mouse", r, () -> L2.mouse.next(r)); }
    public static boolean down(boolean r) { return r && (!open || skip()); }
    public static int delta(int r) { return !open || skip() ? r : 0; }
    public static int mouseX(int r) { return !open || skip() ? r : L2.frozenX; }
    public static int mouseY(int r) { return !open || skip() ? r : L2.frozenY; }
    public static boolean isGrabbed(boolean r) { return !open || skip() ? r : L2.wantGrab; }

    public static boolean setGrabbed(boolean want) {
        if (!open || skip()) return want;
        L2.wantGrab = want;
        return false;
    }

    // LWJGL 3 with SDL
    public static void swapSdl(long win) {
        drawable = true;
        SDL.window(win);
        if (skip() || !open) return;
        guard("swap", false, () -> { SDL.frame(); return true; });
    }

    public static boolean sdlNext(boolean r, Object event) {
        return skip() ? r : guard("events", r, () -> SDL.next(r, event));
    }

    public static boolean setRelative(long win, boolean want) {
        if (!open || skip()) return want;
        SDL.wantRelative = want;
        return false;
    }

    // LWJGL 3 with GLFW
    public static void swap3(long win) {
        drawable = true;
        if (skip() || !open) return;
        guard("swap", false, () -> { L3.frame(win); return true; });
    }

    public static int setInputMode(long win, int mode, int value) {
        if (!open || mode != Glfw.CURSOR || skip()) return value;
        L3.wantMode = value;
        return Glfw.NORMAL;
    }

    public static int getInputMode(int r, long win, int mode) {
        return !open || mode != Glfw.CURSOR || skip() ? r : L3.wantMode;
    }

    public static void setCursorPos(long win, double x, double y) {
        if (skip()) return;
        L3.gameX = x;
        L3.gameY = y;
    }

    public static boolean key(Object cb, long win, int key, int scan, int action, int mods) {
        return !skip() && guard("key", false, () -> L3.key(cb, win, key, scan, action));
    }

    public static boolean button(Object cb, long win, int button, int action, int mods) {
        return !skip() && guard("button", false, () -> L3.button(cb, win, button, action));
    }

    public static boolean chr(Object cb, long win, int cp) { return !skip() && guard("char", false, () -> L3.chr(1, cp)); }
    public static boolean chrMods(Object cb, long win, int cp, int mods) { return !skip() && guard("char", false, () -> L3.chr(2, cp)); }
    public static boolean scroll(Object cb, long win, double x, double y) { return !skip() && guard("scroll", false, () -> L3.scroll(y)); }

    public static boolean cursor(Object cb, long win, double x, double y) {
        return !skip() && guard("cursor", false, () -> L3.cursor(cb, win, x, y));
    }
}
