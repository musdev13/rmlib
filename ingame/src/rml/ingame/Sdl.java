package rml.ingame;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.IntBuffer;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;

/** LWJGL 3 with SDL 3 (26.x): the game polls SDL_PollEvent; our own releases go through SDL's queue as well. */
final class Sdl extends Input {
    private static final String E = "sdl.SDLEvents", V = "sdl.SDLVideo", M = "sdl.SDLMouse", K = "sdl.SDLKeyboard";
    private static final int KEY_DOWN = 0x300, KEY_UP = 0x301, EDITING = 0x302, TEXT = 0x303,
            MOTION = 0x400, BUTTON_DOWN = 0x401, BUTTON_UP = 0x402, WHEEL = 0x403;
    volatile boolean wantRelative;
    private volatile long win;
    private boolean startedText;
    /** Copies of the presses the game holds, to build releases with the right window and key. */
    private final Map<Integer, Object> presses = new HashMap<>();
    private final Set<Integer> synthetic = new HashSet<>();

    Sdl() { super(Keys.SDL); }

    boolean next(boolean got, Object event) throws Throwable {
        while (got && swallow(event)) got = Lw.is(E, "SDL_PollEvent", event);
        return got;
    }

    private boolean swallow(Object e) throws Throwable {
        int type = num(e, "type");
        switch (type) {
            case KEY_DOWN:
            case KEY_UP: {
                Object k = Lw.on(e, "key");
                return press(e, num(k, "scancode"), type == KEY_DOWN, (Boolean) Lw.on(k, "repeat"));
            }
            case BUTTON_DOWN:
            case BUTTON_UP: {
                Object b = Lw.on(e, "button");
                if (Hooks.open) point(b);
                return press(e, Keys.MOUSE + num(b, "button") - 1, type == BUTTON_DOWN, false);
            }
            case MOTION:
                if (Hooks.open) point(Lw.on(e, "motion"));
                return Hooks.open;
            case TEXT:
                if (Hooks.open && typing) ((String) Lw.on(Lw.on(e, "text"), "textString")).codePoints().forEach(ui::type);
                return Hooks.open;
            case WHEEL:
                if (Hooks.open) ui.wheel((int) Math.signum(((Number) Lw.on(Lw.on(e, "wheel"), "y")).doubleValue()));
                return Hooks.open;
            case EDITING:
                return Hooks.open;
            default:
                return false;
        }
    }

    private boolean press(Object e, int id, boolean down, boolean repeat) throws Throwable {
        if (!down && synthetic.remove(id)) return false;
        boolean eat = press(id, 0, down, repeat);
        if (down && !repeat && !eat) {
            Object copy = Lw.call("sdl.SDL_Event", "create");
            Lw.call("system.MemoryUtil", "memCopy", Lw.on(e, "address"), Lw.on(copy, "address"), 128L);
            presses.put(id, copy);
        } else if (!down) {
            presses.remove(id);
        }
        return eat;
    }

    private static int num(Object o, String name) throws Throwable { return ((Number) Lw.on(o, name)).intValue(); }

    private void point(Object e) throws Throwable {
        IntBuffer s = ints(), p = ints();
        Lw.call(V, "SDL_GetWindowSize", win, slice(s, 0), slice(s, 1));
        Lw.call(V, "SDL_GetWindowSizeInPixels", win, slice(p, 0), slice(p, 1));
        ui.mouse(((Number) Lw.on(e, "x")).doubleValue() * p.get(0) / Math.max(1, s.get(0)),
                ((Number) Lw.on(e, "y")).doubleValue() * p.get(1) / Math.max(1, s.get(1)));
    }

    void frame() throws Throwable {
        IntBuffer p = ints();
        Lw.call(V, "SDL_GetWindowSizeInPixels", win, slice(p, 0), slice(p, 1));
        Gl.draw(ui, p.get(0), p.get(1));
    }

    void window(long win) { this.win = win; }

    @Override void sendRelease(int id, int scan) throws Throwable {
        Object e = presses.remove(id);
        if (e == null) return;
        boolean mouse = id >= Keys.MOUSE;
        e.getClass().getMethod("type", int.class).invoke(e, mouse ? BUTTON_UP : KEY_UP);
        Object part = Lw.on(e, mouse ? "button" : "key");
        part.getClass().getMethod("down", boolean.class).invoke(part, false);
        synthetic.add(id);
        Lw.call(E, "SDL_PushEvent", e);
    }

    @Override String paste() {
        try {
            return (String) Lw.call("sdl.SDLClipboard", "SDL_GetClipboardText");
        } catch (Throwable t) {
            Hooks.debug("no clipboard: " + t);
            return null;
        }
    }

    @Override void copy(String text) {
        try {
            Lw.call("sdl.SDLClipboard", "SDL_SetClipboardText", text);
        } catch (Throwable t) {
            Hooks.debug("no clipboard: " + t);
        }
    }

    @Override void grab() throws Throwable {
        IntBuffer s = ints();
        Lw.call(V, "SDL_GetWindowSize", win, slice(s, 0), slice(s, 1));
        wantRelative = Lw.is(M, "SDL_GetWindowRelativeMouseMode", win);
        if (wantRelative) {
            Lw.call(M, "SDL_SetWindowRelativeMouseMode", win, false);
            Lw.call(M, "SDL_WarpMouseInWindow", win, s.get(0) / 2f, s.get(1) / 2f);
        }
        startedText = !Lw.is(K, "SDL_TextInputActive", win);
        if (startedText) Lw.call(K, "SDL_StartTextInput", win);
    }

    @Override void release() throws Throwable {
        if (startedText) Lw.call(K, "SDL_StopTextInput", win);
        if (wantRelative) Lw.call(M, "SDL_SetWindowRelativeMouseMode", win, true);
    }

    private static IntBuffer ints() { return ByteBuffer.allocateDirect(8).order(ByteOrder.nativeOrder()).asIntBuffer(); }

    private static IntBuffer slice(IntBuffer b, int at) {
        IntBuffer d = b.duplicate();
        d.position(at);
        return d.slice();
    }
}
