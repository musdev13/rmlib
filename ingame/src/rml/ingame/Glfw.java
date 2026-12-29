package rml.ingame;

import java.lang.reflect.InvocationTargetException;

/** LWJGL 3 with GLFW: events arrive as callbacks on the main thread. */
final class Glfw extends Input {
    static final int CURSOR = 0x33001, NORMAL = 0x34001, DISABLED = 0x34003;
    private static final String G = "glfw.GLFW";
    int wantMode = NORMAL;
    double gameX, gameY;
    private long win;
    private Object keyCb, buttonCb, cursorCb;
    private int charKind;
    private final int[] w = new int[1], h = new int[1], fw = new int[1], fh = new int[1];

    Glfw() { super(Keys.GLFW); }

    boolean key(Object cb, long win, int key, int scan, int action) throws Throwable {
        keyCb = cb;
        this.win = win;
        return press(key != -1 ? key : -2 - scan, scan, action != 0, action == 2);
    }

    boolean button(Object cb, long win, int button, int action) throws Throwable {
        buttonCb = cb;
        this.win = win;
        return press(Keys.MOUSE + button, 0, action != 0, false);
    }

    /** A game may register both the char and the char-mods callback; the first kind seen is the one we read. */
    boolean chr(int kind, int cp) {
        if (!Hooks.open) return false;
        if (charKind == 0) charKind = kind;
        if (kind == charKind && typing) ui.type(cp);
        return true;
    }

    boolean cursor(Object cb, long win, double x, double y) throws Throwable {
        cursorCb = cb;
        if (!Hooks.open) {
            gameX = x;
            gameY = y;
            return false;
        }
        point(x, y);
        return true;
    }

    boolean scroll(double y) {
        if (Hooks.open) ui.wheel((int) Math.signum(y));
        return Hooks.open;
    }

    private void point(double x, double y) throws Throwable {
        Lw.call(G, "glfwGetWindowSize", win, w, h);
        Lw.call(G, "glfwGetFramebufferSize", win, fw, fh);
        ui.mouse(x * fw[0] / Math.max(1, w[0]), y * fh[0] / Math.max(1, h[0]));
    }

    void frame(long swapped) throws Throwable {
        if (swapped != win) return;
        Lw.call(G, "glfwGetFramebufferSize", win, fw, fh);
        Gl.draw(ui, fw[0], fh[0]);
    }

    @Override void sendRelease(int id, int scan) throws Throwable {
        if (id >= Keys.MOUSE) invoke("MouseButton", buttonCb, win, id - Keys.MOUSE, 0, 0);
        else invoke("Key", keyCb, win, id < -1 ? -1 : id, scan, 0, 0);
    }

    @Override String paste() {
        try {
            return (String) Lw.call(G, "glfwGetClipboardString", win);
        } catch (Throwable t) {
            Hooks.debug("no clipboard: " + t);
            return null;
        }
    }

    @Override void copy(String text) {
        try {
            Lw.call(G, "glfwSetClipboardString", win, text);
        } catch (Throwable t) {
            Hooks.debug("no clipboard: " + t);
        }
    }

    @Override void grab() throws Throwable {
        wantMode = Lw.num(G, "glfwGetInputMode", win, CURSOR);
        if (wantMode != NORMAL) Lw.call(G, "glfwSetInputMode", win, CURSOR, NORMAL);
        double[] p = position();
        point(p[0], p[1]);
    }

    @Override void release() throws Throwable {
        if (wantMode != NORMAL) Lw.call(G, "glfwSetInputMode", win, CURSOR, wantMode);
        if (wantMode == DISABLED) {
            // Continue from where the game last saw the pointer, or the camera would jump.
            Lw.call(G, "glfwSetCursorPos", win, gameX, gameY);
        } else if (cursorCb != null) {
            double[] p = position();
            gameX = p[0];
            gameY = p[1];
            invoke("CursorPos", cursorCb, win, gameX, gameY);
        }
    }

    private double[] position() throws Throwable {
        double[] x = new double[1], y = new double[1];
        Lw.call(G, "glfwGetCursorPos", win, x, y);
        return new double[] {x[0], y[0]};
    }

    private static void invoke(String type, Object cb, Object... args) throws Throwable {
        if (cb == null) return;
        for (java.lang.reflect.Method m : Lw.cls("glfw.GLFW" + type + "CallbackI").getMethods()) {
            if (!m.getName().equals("invoke")) continue;
            try {
                m.invoke(cb, args);
            } catch (InvocationTargetException e) {
                throw e.getCause();
            }
        }
    }
}
