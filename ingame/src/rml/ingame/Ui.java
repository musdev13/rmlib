package rml.ingame;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

/** The menu in the look of the game's containers: a panel with creative tabs, a sunken dirt field and a button strip. */
final class Ui extends Canvas {
    private static final int W = 384, H = 228, EDGE = 8, STRIP = 32, TAB = 28;
    private static final String[][] SECTIONS = {{"Item NBT", "tag"}, {"Plugin config", "config"}, {"Files", "files"}, {"Guides", "guides"}};

    private static final class Zone {
        double x, y, w, h;
        Runnable click;
        String[][] tip;
    }

    private List<Zone> zones = new ArrayList<>();
    private final Nbt nbt = new Nbt();
    private int section;
    private double mx = -1, my = -1;
    private String note;
    private long noteUntil;
    /** Set by the Cancel button; the input side closes the menu. */
    boolean close;

    void mouse(double x, double y) {
        mx = x / scale;
        my = y / scale;
    }

    void click() {
        for (int i = zones.size() - 1; i >= 0; i--) {
            Zone z = zones.get(i);
            if (!over(z.x, z.y, z.w, z.h)) continue;
            if (z.click != null) z.click.run();
            break;
        }
        Hooks.debug("ui click " + (int) mx + "," + (int) my + " section=" + section);
    }

    /** @param notches positive is away from the user */
    void wheel(int notches) { if (section == 0) nbt.wheel(-2 * notches); }

    void select(int i) {
        section = i;
        note = null;
    }

    /** Nothing takes text yet; the input side already delivers it. */
    void type(int cp) { Hooks.debug("ui text " + new String(Character.toChars(cp))); }

    void backspace() {}

    boolean over(double x, double y, double w, double h) { return mx >= x && my >= y && mx < x + w && my < y + h; }

    void zone(double x, double y, double w, double h, Runnable click, String[]... tip) {
        Zone z = new Zone();
        z.x = x;
        z.y = y;
        z.w = w;
        z.h = h;
        z.click = click;
        z.tip = tip;
        zones.add(z);
    }

    ByteBuffer build(int sw, int sh) {
        // The largest scale at which everything fits; on small windows rather a smaller field than tiny letters.
        int extraW = 2 * (7 + EDGE), extraH = 17 + EDGE + STRIP + 7;
        int fit = Math.min(sw / (W + extraW + 8), sh / (H + extraH + TAB + 8));
        int s = Math.max(1, Math.max(fit, Math.min(2, Math.min(sw / 320, sh / 200))));
        if (s != scale) {
            mx = mx * scale / s;
            my = my * scale / s;
            scale = s;
        }
        small = (2 * scale + 2) / 3;
        begin(sw, sh);
        zones = new ArrayList<>();
        int gw = sw / scale, gh = sh / scale;
        int ww = Math.max(60, Math.min(W, gw - extraW - 8)), wh = Math.max(40, Math.min(H, gh - extraH - TAB - 8));
        int pw = ww + extraW, ph = wh + extraH, x = (gw - pw) / 2, y = Math.max(TAB + 4, (gh - ph) / 2);

        tabs(x, y, pw, false);
        panel(x, y, pw, ph);
        tabs(x, y, pw, true);
        text(SECTIONS[section][0], x + 8, y + 6, 0x404040, scale);
        String info = note != null && System.currentTimeMillis() < noteUntil ? note : section == 0 ? "sample data / пример данных" : null;
        if (info != null) text(info, x + pw - 8 - wide(info, small), y + 6 + Math.floor((7 - 7.0 * small / scale) / 2), 0x606060, small);

        int dx = x + 7, dy = y + 17, dw = pw - 14, dh = ph - 24;
        rect(dx, dy, dw, dh, 0x373737);
        rect(dx + 1, dy + 1, dw - 1, dh - 1, 0xFFFFFF);
        clip(dx + 1, dy + 1, dw - 2, dh - 2);
        for (int ty = dy + 1; ty < dy + dh; ty += 32) for (int tx = dx + 1; tx < dx + dw; tx += 32) tile("dirt", tx, ty, 16, 16, 2);
        rect(dx, dy, dw, dh, 0, 191);
        unclip();

        int wx = dx + EDGE, wy = dy + EDGE;
        if (section == 0) {
            nbt.draw(this, wx, wy, ww, wh);
            strip(wx + (ww - 178) / 2, wy + wh + 5);
        } else {
            String t = "Not ready yet / Раздел ещё не готов";
            int size = wide(t, scale) <= ww ? scale : small;
            text(t, x + (pw - wide(t, size)) / 2, wy + wh / 2, 0xD8D8D8, size);
        }

        for (int i = zones.size() - 1; i >= 0; i--) {
            Zone z = zones.get(i);
            if (!over(z.x, z.y, z.w, z.h)) continue;
            if (z.tip.length > 0) tooltip(z.tip, gw, gh);
            break;
        }
        return end();
    }

    private void tabs(int x, int y, int w, boolean front) {
        int left = x + (w - SECTIONS.length * 27 + 1) / 2;
        for (int i = 0; i < SECTIONS.length; i++) {
            if (i == section != front) continue;
            final int id = i;
            int tx = left + i * 27, ty = y - TAB;
            image(front ? "tab_on" : "tab_off", tx, ty, 255);
            image(SECTIONS[i][1], tx + 5, ty + 9, 255);
            zone(tx, ty, 26, TAB, () -> select(id), new String[][] {{SECTIONS[i][0], "FFFFFF"}, {"Ctrl+" + (i + 1), "AAAAAA"}});
        }
    }

    private void panel(int x, int y, int w, int h) {
        int[][] r = {
            {2, 0, w - 5, 1, 0}, {0, 2, 1, h - 5, 0}, {3, h - 1, w - 5, 1, 0}, {w - 1, 3, 1, h - 5, 0}, {1, 1, 1, 1, 0}, {w - 3, 1, 1, 1, 0},
            {w - 2, 2, 1, 1, 0}, {1, h - 3, 1, 1, 0}, {2, h - 2, 1, 1, 0}, {w - 2, h - 2, 1, 1, 0},
            {1, 2, w - 3, h - 5, 0xC6C6C6}, {2, 1, w - 5, h - 3, 0xC6C6C6}, {3, 3, w - 4, h - 5, 0xC6C6C6}, {3, h - 3, w - 5, 1, 0xC6C6C6},
            {2, 1, w - 5, 2, 0xFFFFFF}, {1, 2, 2, h - 5, 0xFFFFFF}, {3, 3, 1, 1, 0xFFFFFF},
            {3, h - 3, w - 5, 2, 0x555555}, {w - 3, 3, 2, h - 5, 0x555555}, {w - 4, h - 4, 1, 1, 0x555555}};
        for (int[] q : r) rect(x + q[0], y + q[1], q[2], q[3], q[4]);
    }

    private void strip(int x, int y) {
        Runnable later = () -> say("Not ready yet / Ещё не готово");
        button("copy", x, y, later, "Copy as...", "SNBT, /give, Paper or Skript");
        button("search", x + 26, y, later, "Search", null);
        button("back", x + 52, y, null, "Undo", "Nothing to undo");
        button("forward", x + 78, y, null, "Redo", "Nothing to redo");
        button("cancel", x + 130, y, () -> close = true, "Close", "Esc");
        button("apply", x + 156, y, null, "Apply", "Sample data cannot be applied");
    }

    private void button(String icon, int x, int y, Runnable click, String tip, String more) {
        boolean on = click != null;
        image(!on ? "button_disabled" : over(x, y, 22, 22) ? "button_highlighted" : "button", x, y, 255);
        Art.Sprite s = art.get(icon);
        image(on ? icon : icon + "_off", x + (22 - s.w) / 2.0, y + (22 - s.h) / 2.0, on ? 255 : 89);
        String[] first = {tip, "FFFFFF"};
        zone(x, y, 22, 22, click, more == null ? new String[][] {first} : new String[][] {first, {more, "AAAAAA"}});
    }

    private void say(String s) {
        note = s;
        noteUntil = System.currentTimeMillis() + 5000;
    }

    private void tooltip(String[][] rows, int gw, int gh) {
        double w = 0;
        for (String[] r : rows) w = Math.max(w, wide(r[0], scale));
        int h = rows.length * 10 + (rows.length > 1 ? 0 : -2);
        double x = Math.floor(mx) + 12, y = Math.floor(my) - 12;
        if (x + w + 5 > gw) x = Math.max(5, Math.floor(mx) - w - 12);
        y = Math.max(5, Math.min(y, gh - h - 5));
        rect(x - 3, y - 4, w + 6, h + 8, 0x100010, 240);
        rect(x - 4, y - 3, 1, h + 6, 0x100010, 240);
        rect(x + w + 3, y - 3, 1, h + 6, 0x100010, 240);
        rect(x - 3, y - 3, w + 6, 1, 0x2D0A63);
        rect(x - 3, y + h + 2, w + 6, 1, 0x1C0A3F);
        rect(x - 3, y - 2, 1, h + 4, 0x25094F);
        rect(x + w + 2, y - 2, 1, h + 4, 0x25094F);
        for (int i = 0; i < rows.length; i++) {
            int c = Integer.parseInt(rows[i][1], 16);
            double ty = y + i * 10 + (i > 0 ? 2 : 0);
            text(rows[i][0], x + 1, ty + 1, c >> 2 & 0x3F3F3F, scale);
            text(rows[i][0], x, ty, c, scale);
        }
    }
}
