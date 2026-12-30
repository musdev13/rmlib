package rml.ingame;

/** A text field of one or many lines, with caret, selection and clipboard. */
final class Editor {
    private static final int TEXT = 0xD8D8D8, KEY = 0x8FC7FF, STR = 0xA5D68A, NUM = 0xF0B866, PUNCT = 0x9A9A9A;
    private static final int LIMIT = 200000;

    private final boolean many;
    private final StringBuilder s = new StringBuilder();
    private int caret, anchor, top, shown = 1;
    private double shift, tx, ty, lh;
    /** Shows the caret in the next frame; the wheel must not pull the text back to it. */
    private boolean follow;
    /** The line (from 0) to mark as wrong, or -1. */
    int wrong = -1;

    Editor(boolean many) { this.many = many; }

    String text() { return s.toString(); }

    /** Replaces the text; the caret stays about where it was. */
    void set(String t) {
        if (t.contentEquals(s)) return;
        s.setLength(0);
        s.append(t);
        caret = anchor = Math.min(caret, s.length());
        follow = true;
    }

    void selectAll() {
        anchor = 0;
        caret = s.length();
    }

    private int from() { return Math.min(caret, anchor); }
    private int to() { return Math.max(caret, anchor); }

    private boolean insert(String t) {
        if (s.length() - (to() - from()) + t.length() > LIMIT) return false;
        s.replace(from(), to(), t);
        caret = anchor = from() + t.length();
        follow = true;
        return true;
    }

    boolean type(int cp) { return insert(new String(Character.toChars(cp))); }

    private int start(int at) { return s.lastIndexOf("\n", at - 1) + 1; }

    private int end(int at) {
        int e = s.indexOf("\n", at);
        return e < 0 ? s.length() : e;
    }

    private int word(int at, int by) {
        do at += by; while (at > 0 && at < s.length() && Character.isLetterOrDigit(s.charAt(at)) == Character.isLetterOrDigit(s.charAt(at - 1)));
        return Math.max(0, Math.min(s.length(), at));
    }

    private boolean delete(int by, boolean word) {
        if (caret == anchor) caret = word ? word(caret, by) : Math.max(0, Math.min(s.length(), caret + by));
        return from() != to() && insert("");
    }

    /** @return whether the text changed */
    boolean key(int k, boolean ctrl, boolean shift, Input input, boolean locked) {
        int at = caret, line = start(caret);
        switch (k) {
            case Keys.LEFT: at = ctrl ? word(caret, -1) : caret != anchor && !shift ? from() : caret - 1; break;
            case Keys.RIGHT: at = ctrl ? word(caret, 1) : caret != anchor && !shift ? to() : caret + 1; break;
            case Keys.UP: at = move(-1); break;
            case Keys.DOWN: at = move(1); break;
            case Keys.PAGE_UP: at = move(-20); break;
            case Keys.PAGE_DOWN: at = move(20); break;
            case Keys.HOME:
                int in = line;
                while (in < s.length() && s.charAt(in) == ' ') in++;
                at = ctrl ? 0 : caret == in ? line : in;
                break;
            case Keys.END: at = ctrl ? s.length() : end(caret); break;
            case Keys.BACKSPACE: return !locked && delete(-1, ctrl);
            case Keys.DELETE: return !locked && delete(1, ctrl);
            case Keys.ENTER:
                if (!many || locked) return false;
                int n = line;
                while (n < caret && s.charAt(n) == ' ') n++;
                boolean opened = caret > line && "{[".indexOf(s.charAt(caret - 1)) >= 0;
                return insert("\n" + s.substring(line, n) + (opened ? "  " : ""));
            case Keys.A: if (ctrl) selectAll(); return false;
            case Keys.C: case Keys.X:
                if (!ctrl || from() == to()) return false;
                input.copy(s.substring(from(), to()));
                return k == Keys.X && !locked && insert("");
            case Keys.V:
                if (!ctrl || locked) return false;
                String t = input.paste();
                if (t == null || t.isEmpty()) return false;
                t = t.replace("\r\n", "\n").replace('\r', '\n').replace("\t", "  ");
                return insert(many ? t : t.trim().replace('\n', ' '));
            default: return false;
        }
        caret = Math.max(0, Math.min(s.length(), at));
        if (!shift) anchor = caret;
        follow = true;
        return false;
    }

    private int move(int lines) {
        int at = caret, column = caret - start(caret);
        for (int i = 0; i < Math.abs(lines); i++) {
            int next = lines < 0 ? start(at) - 1 : end(at) + 1;
            if (next < 0 || next > s.length()) break;
            at = next;
        }
        return Math.min(start(at) + column, end(at));
    }

    void wheel(int notches) { top -= notches * 2; }

    static int line(String t, int at) {
        int n = 0;
        for (int i = 0; i < at && i < t.length(); i++) if (t.charAt(i) == '\n') n++;
        return n;
    }

    private int lineStart(int line) {
        int at = 0;
        for (int i = 0; i < line; i++) {
            int e = s.indexOf("\n", at);
            if (e < 0) return -1;
            at = e + 1;
        }
        return at;
    }

    /** The mouse was pressed here, or moves with the button held. */
    void point(Ui g, double x, double y, boolean drag) {
        int line = many ? Math.max(0, top + (int) Math.floor((y - ty) / lh)) : 0, at = lineStart(line);
        if (at < 0) {
            at = s.length();
        } else {
            double cx = tx - shift;
            int e = end(at);
            while (at < e) {
                double w = g.wide(s.substring(at, at + 1), g.small);
                if (cx + w / 2 > x) break;
                cx += w;
                at++;
            }
        }
        if (drag && at == caret) return;
        caret = at;
        if (!drag) anchor = at;
        follow = true;
    }

    /** A dark field; for many lines with their numbers. */
    void draw(final Ui g, final double x, final double y, double w, double h, String hint, boolean focus, boolean locked) {
        double u = g.small / (double) g.scale, gut = many ? 24 * u + 2 : 0;
        lh = 10 * u;
        g.rect(x, y, w, h, focus && !locked ? 0xA0A0A0 : 0x5E5E5E);
        g.rect(x + 1, y + 1, w - 2, h - 2, many ? 0x1B1B1B : locked ? 0x262626 : 0);
        g.zone(x, y, w, h, () -> g.focus(this));
        tx = x + gut + 4;
        ty = many ? y + 3 : y + Math.floor((h - 7 * u) / 2);
        shown = many ? Math.max(1, (int) ((h - 5) / lh)) : 1;
        int lines = many ? line(s.toString(), s.length()) + 1 : 1, at = line(s.toString(), caret);
        double wide = w - gut - 10, cx = g.wide(s.substring(start(caret), caret), g.small);
        if (follow) {
            if (at < top) top = at;
            if (at >= top + shown) top = at - shown + 1;
            if (cx - shift > wide) shift = cx - wide;
            if (cx < shift) shift = Math.max(0, cx - 20);
            follow = false;
        }
        top = Math.max(0, Math.min(top, lines - shown));
        g.clip(x + 1, y + 1, w - 2, h - 2);
        if (many) g.rect(x + 1, y + 1, gut, h - 2, 0x262626);
        int ls = Math.max(0, lineStart(top));
        for (int i = 0; i < shown && top + i < lines; i++) {
            int e = end(ls), n = top + i;
            double ly = ty + i * lh;
            if (n == wrong) g.rect(x + 1 + gut, ly - 1.5 * u, w - 2 - gut, lh, 0x3A2020);
            if (many) {
                String no = String.valueOf(n + 1);
                g.text(no, x + gut - 1 - g.wide(no, g.small), ly, n == wrong ? 0xFF6B6B : 0x5E5E5E, g.small);
                g.clip(x + 1 + gut, y + 1, w - 2 - gut, h - 2);
            }
            int a = Math.max(from(), ls), b = Math.min(to(), e);
            if (focus && from() != to() && a <= b) {
                double sx = tx - shift + g.wide(s.substring(ls, a), g.small), sw = g.wide(s.substring(a, b), g.small);
                g.rect(sx, ly - 1.5 * u, sw + (to() > e ? 2 : 0), lh, 0x2B4F77);
            }
            row(g, ls, e, tx - shift, ly, locked, x + w);
            if (focus && !locked && n == at && System.currentTimeMillis() / 400 % 2 == 0) g.rect(tx - shift + cx, ly - 1.5 * u, 1, lh, 0xD0D0D0);
            if (many) g.clip(x + 1, y + 1, w - 2, h - 2);
            ls = e + 1;
        }
        if (s.length() == 0 && hint != null) g.text(RecipesView.fit(g, hint, wide), tx, ty, 0x707070, g.small);
        g.unclip();
        if (lines > shown) {
            double th = Math.max(12, (h - 2) * shown / lines);
            g.rect(x + w - 4, y + 1 + (h - 2 - th) * top / (lines - shown), 3, th, 0x5E5E5E);
        }
    }

    /** Draws one line; the colours need no state from the lines before, since our texts keep quotes within a line. */
    private void row(Ui g, int from, int to, double x, double y, boolean locked, double right) {
        if (!many) {
            g.text(s.substring(from, to), x, y, locked ? 0x8C8C8C : 0xE0E0E0, g.small);
            return;
        }
        for (int i = from; i < to && x < right; ) {
            int j = i + 1;
            char c = s.charAt(i);
            int color = PUNCT;
            if (c == '"' || c == '\'') {
                while (j < to && s.charAt(j) != c) j += s.charAt(j) == '\\' ? 2 : 1;
                j = Math.min(to, j + 1);
                color = STR;
            } else if (Snbt.bare(c)) {
                while (j < to && Snbt.bare(s.charAt(j))) j++;
                color = Character.isDigit(c) || c == '-' ? NUM : TEXT;
            } else {
                while (j < to && !Snbt.bare(s.charAt(j)) && "\"'".indexOf(s.charAt(j)) < 0) j++;
            }
            if (color != PUNCT && j < to && s.charAt(j) == ':') color = KEY;
            x += g.text(s.substring(i, j), x, y, color, g.small);
            i = j;
        }
    }
}
