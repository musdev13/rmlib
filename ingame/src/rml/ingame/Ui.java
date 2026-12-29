package rml.ingame;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** The window: state and layout, in framebuffer pixels with the origin at the top left. */
final class Ui {
    /** Texture coordinates, RGBA bytes, position: the layout of GL_T2F_C4UB_V3F. */
    static final int STRIDE = 24;
    private static final int W = 460, H = 260;
    private static final String[] TABS = {"Главная", "Settings"};
    Font font;
    private final StringBuilder text = new StringBuilder();
    private boolean focus = true;
    private int tab, clicks;
    private double mx, my;
    private int left, top, scale = 1, sw, sh;
    private ByteBuffer out = ByteBuffer.allocateDirect(6 * STRIDE * 1024).order(ByteOrder.nativeOrder());

    void mouse(double x, double y) { mx = x; my = y; }
    void type(int cp) { if (focus && font != null && width(text) + font.glyph(cp).advance < W - 56) text.appendCodePoint(cp); debug(); }
    void backspace() { if (focus && text.length() > 0) text.setLength(text.offsetByCodePoints(text.length(), -1)); debug(); }

    void click() {
        clicks++;
        for (int i = 0; i < TABS.length; i++) if (over(20 + i * 130, 54, 120, 32)) tab = i;
        focus = over(20, 136, W - 40, 34);
        debug();
    }

    private void debug() { Hooks.debug("ui tab=" + tab + " focus=" + focus + " text=" + text + " mouse=" + (int) mx + "," + (int) my); }

    private boolean over(int x, int y, int w, int h) {
        double px = (mx - left) / scale, py = (my - top) / scale;
        return px >= x && py >= y && px < x + w && py < y + h;
    }

    ByteBuffer build(int sw, int sh) {
        this.sw = sw;
        this.sh = sh;
        scale = Math.max(1, Math.min(sw / 640, sh / 480));
        left = (sw - W * scale) / 2;
        top = (sh - H * scale) / 2;
        out.clear();
        rect(-1, -1, W + 2, H + 2, 0x4A4F5CFF);
        rect(0, 0, W, H, 0x16181DF2);
        rect(0, 0, W, 40, 0x20232BFF);
        text(16, 10, "RML — внутриигровое меню", 0xF2F4F8FF);
        for (int i = 0; i < TABS.length; i++) {
            int x = 20 + i * 130;
            rect(x, 54, 120, 32, i == tab ? 0x3D6FE0FF : over(x, 54, 120, 32) ? 0x343946FF : 0x282C36FF);
            text(x + (120 - width(TABS[i])) / 2, 60, TABS[i], 0xFFFFFFFF);
        }
        text(20, 106, tab == 0 ? "Поле ввода / text field:" : "Second tab, вторая вкладка:", 0xAEB4C2FF);
        rect(20, 136, W - 40, 34, focus ? 0x3D6FE0FF : 0x3A3F4BFF);
        rect(21, 137, W - 42, 32, 0x0E1014FF);
        int end = text(28, 143, text, 0xFFFFFFFF);
        if (focus && System.currentTimeMillis() / 500 % 2 == 0) rect(end + 1, 143, 1, 20, 0xFFFFFFFF);
        text(20, 186, "Clicks: " + clicks + "   Ёё Щщ Ъъ Її", 0xAEB4C2FF);
        text(20, 218, "Right Shift / Esc — закрыть", 0x7C8496FF);
        out.flip();
        return out;
    }

    private int width(CharSequence s) {
        int w = 0;
        for (int i = 0; i < s.length(); i++) w += font.glyph(s.charAt(i)).advance;
        return w;
    }

    private int text(int x, int y, CharSequence s, int rgba) {
        for (int i = 0; i < s.length(); i++) {
            Font.Glyph g = font.glyph(s.charAt(i));
            quad(x + g.dx, y + g.dy, g.w, g.h, g.x, g.y, g.x + g.w, g.y + g.h, rgba);
            x += g.advance;
        }
        return x;
    }

    private void rect(int x, int y, int w, int h, int rgba) { quad(x, y, w, h, 1.5f, 1.5f, 1.5f, 1.5f, rgba); }

    private void quad(int x, int y, int w, int h, float u0, float v0, float u1, float v1, int rgba) {
        if (out.remaining() < 6 * STRIDE) return;
        vertex(x, y, u0, v0, rgba);
        vertex(x, y + h, u0, v1, rgba);
        vertex(x + w, y + h, u1, v1, rgba);
        vertex(x, y, u0, v0, rgba);
        vertex(x + w, y + h, u1, v1, rgba);
        vertex(x + w, y, u1, v0, rgba);
    }

    private void vertex(int x, int y, float u, float v, int c) {
        out.putFloat(u / font.width).putFloat(v / font.height);
        out.put((byte) (c >> 24)).put((byte) (c >> 16)).put((byte) (c >> 8)).put((byte) c);
        out.putFloat((left + x * scale) * 2f / sw - 1).putFloat(1 - (top + y * scale) * 2f / sh).putFloat(0);
    }
}
