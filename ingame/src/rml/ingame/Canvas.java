package rml.ingame;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** Collects quads. Coordinates are GUI points; edges are rounded to screen pixels, so nothing is ever blurred. */
class Canvas {
    /** Texture coordinates, RGBA bytes, position: the layout of GL_T2F_C4UB_V3F. */
    static final int STRIDE = 24;
    private static final int QUADS = 12288;
    private final ByteBuffer out = ByteBuffer.allocateDirect(QUADS * 6 * STRIDE).order(ByteOrder.nativeOrder());
    Art art;
    /** Screen pixels per GUI point, and per font pixel of the small text. */
    int scale = 1, small = 1;
    private int sw, sh, cx0, cy0, cx1, cy1;

    final void begin(int sw, int sh) {
        this.sw = sw;
        this.sh = sh;
        out.clear();
        unclip();
    }

    final ByteBuffer end() {
        out.flip();
        return out;
    }

    private int px(double v) { return (int) Math.round(v * scale); }

    final void clip(double x, double y, double w, double h) {
        cx0 = px(x);
        cy0 = px(y);
        cx1 = px(x + w);
        cy1 = px(y + h);
    }

    final void unclip() {
        cx0 = cy0 = 0;
        cx1 = sw;
        cy1 = sh;
    }

    /** @param color 0xRRGGBB */
    final void rect(double x, double y, double w, double h, int color) { rect(x, y, w, h, color, 255); }

    final void rect(double x, double y, double w, double h, int color, int alpha) {
        quad(px(x), px(y), px(x + w), px(y + h), 1.5f, 1.5f, 1.5f, 1.5f, color, alpha);
    }

    final void image(String name, double x, double y, int alpha) {
        Art.Sprite s = art.get(name);
        int l = px(x), t = px(y);
        quad(l, t, l + s.w * scale, t + s.h * scale, s.x, s.y, s.x + s.w, s.y + s.h, 0xFFFFFF, alpha);
    }

    /** An item picture, 16 points large whatever its resolution. */
    final void item(Art.Sprite s, double x, double y) {
        int l = px(x), t = px(y);
        quad(l, t, l + 16 * scale, t + 16 * scale, s.x, s.y, s.x + s.w, s.y + s.h, 0xFFFFFF, 255);
    }

    /** A picture stretched to w x h points. */
    final void picture(Art.Sprite s, double x, double y, double w, double h) {
        quad(px(x), px(y), px(x + w), px(y + h), s.x, s.y, s.x + s.w, s.y + s.h, 0xFFFFFF, 255);
    }

    /** The top left w x h pixels of a picture, each {@code zoom} points large. */
    final void tile(String name, double x, double y, int w, int h, int zoom) {
        Art.Sprite s = art.get(name);
        int l = px(x), t = px(y);
        quad(l, t, l + w * zoom * scale, t + h * zoom * scale, s.x, s.y, s.x + w, s.y + h, 0xFFFFFF, 255);
    }

    /** Draws at {@code size} screen pixels per font pixel and returns the width in points. */
    final double text(CharSequence s, double x, double y, int color, int size) {
        int l = px(x), t = px(y), from = l;
        for (int i = 0; i < s.length(); i++) {
            Art.Sprite g = art.letter(s.charAt(i));
            if (g != null) quad(l, t + g.dy * size, l + g.w * size, t + (g.dy + g.h) * size, g.x, g.y, g.x + g.w, g.y + g.h, color, 255);
            l += art.advance(s.charAt(i)) * size;
        }
        return (l - from) / (double) scale;
    }

    final double wide(CharSequence s, int size) { return art.width(s) * size / (double) scale; }

    private void quad(int l, int t, int r, int b, float u0, float v0, float u1, float v1, int color, int alpha) {
        if (r <= l || b <= t) return;
        float du = (u1 - u0) / (r - l), dv = (v1 - v0) / (b - t);
        int l2 = Math.max(l, cx0), t2 = Math.max(t, cy0), r2 = Math.min(r, cx1), b2 = Math.min(b, cy1);
        if (r2 <= l2 || b2 <= t2 || out.remaining() < 6 * STRIDE) return;
        u1 = u0 + du * (r2 - l);
        v1 = v0 + dv * (b2 - t);
        u0 += du * (l2 - l);
        v0 += dv * (t2 - t);
        int c = color << 8 | alpha;
        vertex(l2, t2, u0, v0, c);
        vertex(l2, b2, u0, v1, c);
        vertex(r2, b2, u1, v1, c);
        vertex(l2, t2, u0, v0, c);
        vertex(r2, b2, u1, v1, c);
        vertex(r2, t2, u1, v0, c);
    }

    private void vertex(int x, int y, float u, float v, int c) {
        out.putFloat(u / Art.SIZE).putFloat(v / Art.SIZE);
        out.put((byte) (c >> 24)).put((byte) (c >> 16)).put((byte) (c >> 8)).put((byte) c);
        out.putFloat(x * 2f / sw - 1).putFloat(1 - y * 2f / sh).putFloat(0);
    }
}
