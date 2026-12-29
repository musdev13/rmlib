package rml.ingame;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.TreeSet;

/** The editor of one file: its text, caret, selection, undo and folded blocks, and how they are drawn. */
final class CodeArea {
    private static final long MERGE = 900;
    private static final int ROW_LIMIT = 100000;

    private static final class Op {
        int at, caret;
        String out, in;
        long time;
        /** Whether typing may still add to it. */
        boolean typed;
    }

    private static final class Row {
        final int from, to, line;
        final boolean first;
        /** Indent of a continuation row, in font pixels. */
        final int indent;
        /** Lines folded away behind this row. */
        int folded;

        Row(int from, int to, int line, boolean first, int indent) {
            this.from = from;
            this.to = to;
            this.line = line;
            this.first = first;
            this.indent = indent;
        }
    }

    final int language;
    boolean locked;
    private final StringBuilder s = new StringBuilder();
    private int caret, anchor, top, shown = 1;
    /** Counts changes of the text. */
    int version;
    private int[] starts;
    private final ArrayDeque<Op> undo = new ArrayDeque<>(), redo = new ArrayDeque<>();
    private final TreeSet<Integer> folds = new TreeSet<>();
    private List<Row> rows;
    private int rowsFor = -1;
    private Art art;
    private int room;
    private boolean follow;
    private double tx, ty, lh, unit, left;
    private long clickedAt;
    private int clicks, clickedPos = -1;
    /** The line to mark as wrong, or -1. */
    int wrong = -1;
    /** What the search looks for, lower case; empty for none. */
    String find = "";

    CodeArea(int language, String text) {
        this.language = language;
        s.append(text);
        // A comment at the head of a config says what the file is; it takes the first screen.
        if (language == Syntax.YAML && comment(0) && lines() > 1 && comment(1)) folds.add(0);
    }

    String text() { return s.toString(); }

    private int[] starts() {
        if (starts == null) {
            int n = 1;
            for (int i = 0; i < s.length(); i++) if (s.charAt(i) == '\n') n++;
            starts = new int[n];
            for (int i = 0, l = 1; i < s.length(); i++) if (s.charAt(i) == '\n') starts[l++] = i + 1;
        }
        return starts;
    }

    int lines() { return starts().length; }

    private int lineOf(int at) {
        int i = java.util.Arrays.binarySearch(starts(), at);
        return i >= 0 ? i : -i - 2;
    }

    private int start(int line) { return starts()[line]; }
    private int end(int line) { return line + 1 < lines() ? starts()[line + 1] - 1 : s.length(); }

    int line() { return lineOf(caret); }
    int column() { return caret - start(line()); }

    private int from() { return Math.min(caret, anchor); }
    private int to() { return Math.max(caret, anchor); }

    // Folding

    private int indent(int line) {
        int i = start(line), e = end(line);
        while (i < e && s.charAt(i) == ' ') i++;
        return i == e ? -1 : i - start(line);
    }

    private boolean comment(int line) {
        int i = start(line) + Math.max(0, indent(line));
        return i < end(line) && s.charAt(i) == '#' && language != Syntax.JSON;
    }

    /** The last line of the block that begins here, or {@code line} if none does. */
    private int foldEnd(int line) {
        int n = lines(), last = line;
        if (comment(line)) {
            if (line > 0 && comment(line - 1)) return line;
            while (last + 1 < n && comment(last + 1)) last++;
            return last;
        }
        int own = indent(line);
        if (own < 0) return line;
        for (int i = line + 1; i < n; i++) {
            int in = indent(i);
            if (in < 0) continue;
            if (in <= own) break;
            last = i;
        }
        return last;
    }

    private boolean foldable(int line) {
        if (comment(line)) return (line == 0 || !comment(line - 1)) && line + 1 < lines() && comment(line + 1);
        int own = indent(line);
        if (own < 0) return false;
        for (int i = line + 1; i < lines(); i++) if (indent(i) >= 0) return indent(i) > own;
        return false;
    }

    private void toggle(int line) {
        if (!folds.remove(line)) {
            int last = foldEnd(line);
            if (last == line) return;
            folds.add(line);
            int at = lineOf(caret);
            if (at > line && at <= last) caret = anchor = end(line);
        }
        rows = null;
    }

    /** Opens whatever hides the caret. */
    private void reveal() {
        int at = lineOf(caret);
        for (Integer f : new ArrayList<>(folds.headSet(at, false))) {
            if (foldEnd(f) >= at) {
                folds.remove(f);
                rows = null;
            }
        }
    }

    // Changes

    private void replace(int at, int length, String in) {
        int first = lineOf(at), removed = lineOf(at + length) - first;
        s.replace(at, at + length, in);
        int added = 0;
        for (int i = 0; i < in.length(); i++) if (in.charAt(i) == '\n') added++;
        if (added != removed) {
            TreeSet<Integer> moved = new TreeSet<>();
            for (int f : folds) {
                if (f <= first) moved.add(f);
                else if (f > first + removed) moved.add(f + added - removed);
            }
            folds.clear();
            folds.addAll(moved);
        }
        starts = null;
        rows = null;
        version++;
        follow = true;
    }

    /** Puts {@code in} instead of the selection; {@code typed} joins letters typed quickly into one step. */
    private boolean insert(String in, boolean typed) {
        if (locked || s.length() - (to() - from()) + in.length() > TextFile.LIMIT || in.isEmpty() && from() == to()) return false;
        long now = System.currentTimeMillis();
        Op last = undo.peek();
        if (typed && last != null && last.typed && from() == to() && from() == last.at + last.in.length() && now - last.time < MERGE) {
            last.in += in;
            last.time = now;
        } else {
            Op op = new Op();
            op.at = from();
            op.caret = caret;
            op.out = s.substring(from(), to());
            op.in = in;
            op.time = now;
            op.typed = typed;
            undo.push(op);
            while (undo.size() > 200) undo.removeLast();
        }
        redo.clear();
        int at = from();
        replace(at, to() - at, in);
        caret = anchor = at + in.length();
        return true;
    }

    boolean type(int cp) { return insert(new String(Character.toChars(cp)), true); }

    boolean canUndo() { return !locked && !undo.isEmpty(); }
    boolean canRedo() { return !locked && !redo.isEmpty(); }

    void undo() {
        Op op = locked ? null : undo.poll();
        if (op == null) return;
        replace(op.at, op.in.length(), op.out);
        caret = anchor = Math.min(s.length(), op.caret);
        op.typed = false;
        redo.push(op);
    }

    void redo() {
        Op op = locked ? null : redo.poll();
        if (op == null) return;
        replace(op.at, op.out.length(), op.in);
        caret = anchor = op.at + op.in.length();
        undo.push(op);
    }

    private int word(int at, int by) {
        do at += by; while (at > 0 && at < s.length() && Character.isLetterOrDigit(s.charAt(at)) == Character.isLetterOrDigit(s.charAt(at - 1)));
        return Math.max(0, Math.min(s.length(), at));
    }

    void key(int k, boolean ctrl, boolean shift, Input input) {
        int at = caret, line = lineOf(caret);
        switch (k) {
            case Keys.LEFT: at = ctrl ? word(caret, -1) : caret != anchor && !shift ? from() : caret - 1; break;
            case Keys.RIGHT: at = ctrl ? word(caret, 1) : caret != anchor && !shift ? to() : caret + 1; break;
            case Keys.UP: at = vertical(-1); break;
            case Keys.DOWN: at = vertical(1); break;
            case Keys.PAGE_UP: at = vertical(-20); break;
            case Keys.PAGE_DOWN: at = vertical(20); break;
            case Keys.HOME:
                int in = start(line) + Math.max(0, indent(line));
                at = ctrl ? 0 : caret == in ? start(line) : in;
                break;
            case Keys.END: at = ctrl ? s.length() : end(line); break;
            case Keys.BACKSPACE: case Keys.DELETE:
                if (locked) return;
                if (caret == anchor) caret = ctrl ? word(caret, k == Keys.DELETE ? 1 : -1) : Math.max(0, Math.min(s.length(), caret + (k == Keys.DELETE ? 1 : -1)));
                insert("", false);
                return;
            case Keys.ENTER: {
                int n = start(line);
                while (n < from() && s.charAt(n) == ' ') n++;
                String before = s.substring(start(lineOf(from())), from()).trim();
                boolean deeper = before.endsWith("{") || before.endsWith("[") || language == Syntax.YAML && before.endsWith(":");
                insert("\n" + s.substring(start(line), n) + (deeper ? "  " : ""), false);
                return;
            }
            case Keys.TAB: insert("  ", false); return;
            case Keys.A:
                if (ctrl) {
                    anchor = 0;
                    caret = s.length();
                }
                return;
            case Keys.C: case Keys.X: {
                if (!ctrl) return;
                // Without a selection the whole line is taken.
                int a = from() == to() ? start(line) : from(), b = from() == to() ? Math.min(s.length(), end(line) + 1) : to();
                input.copy(s.substring(a, b));
                if (k == Keys.X && !locked) {
                    anchor = a;
                    caret = b;
                    insert("", false);
                }
                return;
            }
            case Keys.V: {
                if (!ctrl || locked) return;
                String t = input.paste();
                if (t != null) insert(t.replace("\r\n", "\n").replace('\r', '\n'), false);
                return;
            }
            case Keys.Z:
                if (ctrl && shift) redo();
                else if (ctrl) undo();
                return;
            case Keys.Y:
                if (ctrl) redo();
                return;
            default: return;
        }
        caret = Math.max(0, Math.min(s.length(), at));
        if (!shift) anchor = caret;
        follow = true;
        reveal();
    }

    // Search

    private boolean matches(int at) {
        for (int i = 0; i < find.length(); i++) {
            char a = s.charAt(at + i), b = find.charAt(i);
            if (a != b && Character.toLowerCase(a) != Character.toLowerCase(b) && Character.toUpperCase(a) != Character.toUpperCase(b)) return false;
        }
        return true;
    }

    /** Where the search matches, in order; at most a thousand. */
    private List<Integer> found = new ArrayList<>();
    private String foundFor = "";
    private int foundVersion = -1;

    List<Integer> found() {
        if (foundVersion != version || !foundFor.equals(find)) {
            foundVersion = version;
            foundFor = find;
            found = new ArrayList<>();
            for (int i = 0; !find.isEmpty() && i + find.length() <= s.length() && found.size() < 1000; i++) {
                if (matches(i)) {
                    found.add(i);
                    i += find.length() - 1;
                }
            }
        }
        return found;
    }

    /** Selects the next match, or the one before; after the selection, or at it while the query is typed. */
    void seek(boolean back, boolean stay) {
        List<Integer> f = found();
        if (f.isEmpty()) return;
        int at = -1;
        if (back) {
            for (int i : f) if (i < from()) at = i;
            if (at < 0) at = f.get(f.size() - 1);
        } else {
            for (int i : f) if (at < 0 && (stay ? i >= from() : i > from() || from() == to() && i == from())) at = i;
            if (at < 0) at = f.get(0);
        }
        anchor = at;
        caret = at + find.length();
        follow = true;
        reveal();
    }

    /** "2/5": which match is selected and how many there are. */
    String position() {
        List<Integer> f = found();
        int i = java.util.Collections.binarySearch(f, from());
        return (i < 0 ? "-" : "" + (i + 1)) + "/" + f.size();
    }

    void show(int line) {
        caret = anchor = start(Math.max(0, Math.min(line, lines() - 1)));
        follow = true;
        reveal();
    }

    // Layout

    private int advance(char c) { return c == '\t' ? 16 : c == '\r' ? 0 : art.advance(c); }

    private void layout() {
        if (rows != null && rowsFor == room) return;
        rowsFor = room;
        rows = new ArrayList<>();
        int n = lines();
        for (int line = 0; line < n && rows.size() < ROW_LIMIT; line++) {
            int a = start(line), e = end(line);
            int hang = Math.min(room / 2, (Math.max(0, indent(line)) + 2) * 4);
            boolean first = true;
            do {
                int w = first ? 0 : hang, i = a, space = -1;
                while (i < e && (w + advance(s.charAt(i)) <= room || i == a)) {
                    w += advance(s.charAt(i));
                    if (s.charAt(i) == ' ') space = i;
                    i++;
                }
                // Break after a space where there is one in the last third.
                if (i < e && space > a + (i - a) * 2 / 3) i = space + 1;
                rows.add(new Row(a, i, line, first, first ? 0 : hang));
                a = i;
                first = false;
            } while (a < e);
            if (folds.contains(line)) {
                int last = foldEnd(line);
                if (last > line) {
                    rows.get(rows.size() - 1).folded = last - line;
                    line = last;
                } else {
                    folds.remove(line);
                }
            }
        }
    }

    private int rowOf(int at) {
        int lo = 0, hi = rows.size() - 1;
        while (lo < hi) {
            int mid = (lo + hi + 1) / 2;
            if (rows.get(mid).from <= at) lo = mid;
            else hi = mid - 1;
        }
        return lo;
    }

    private int width(int from, int to) {
        int w = 0;
        for (int i = from; i < to; i++) w += advance(s.charAt(i));
        return w;
    }

    /** The position in a row nearest to {@code w} font pixels from the left edge of the text. */
    private int at(int row, double w) {
        Row r = rows.get(row);
        double x = r.indent;
        int i = r.from;
        while (i < r.to && x + advance(s.charAt(i)) / 2.0 < w) x += advance(s.charAt(i++));
        // The end of a wrapped row is the start of the next one.
        if (i == r.to && row + 1 < rows.size() && rows.get(row + 1).line == r.line && i > r.from) i--;
        return i;
    }

    private int vertical(int by) {
        if (art == null) return caret;
        layout();
        int row = rowOf(caret), to = Math.max(0, Math.min(rows.size() - 1, row + by));
        return to == row ? caret : at(to, rows.get(row).indent + width(rows.get(row).from, caret));
    }

    void wheel(int notches) { top -= notches * 3; }

    /** The mouse was pressed here, or moves with the button held. */
    void point(double x, double y, boolean drag) {
        if (rows == null) layout();
        int row = Math.max(0, Math.min(rows.size() - 1, top + (int) Math.floor((y - ty) / lh)));
        if (!drag && x < left) {
            Row r = rows.get(row);
            if (r.first && (foldable(r.line) || folds.contains(r.line))) toggle(r.line);
            clickedPos = -1;
            return;
        }
        int p = at(row, (x - tx) / unit);
        if (drag) {
            if (clicks > 1 || p == caret) return;
            caret = p;
        } else {
            long now = System.currentTimeMillis();
            clicks = p == clickedPos && now - clickedAt < 500 ? clicks + 1 : 1;
            clickedAt = now;
            clickedPos = p;
            caret = anchor = p;
            if (clicks == 2) {
                while (anchor > 0 && Character.isLetterOrDigit(s.charAt(anchor - 1))) anchor--;
                while (caret < s.length() && Character.isLetterOrDigit(s.charAt(caret))) caret++;
            } else if (clicks > 2) {
                anchor = start(rows.get(row).line);
                caret = Math.min(s.length(), end(rows.get(row).line) + 1);
            }
        }
        follow = true;
    }

    void draw(Ui g, double x, double y, double w, double h, boolean focus) {
        art = g.art;
        unit = g.small / (double) g.scale;
        double u = unit, gut = 30 * u + 4;
        lh = 10 * u;
        tx = x + gut + 3;
        ty = y + 3;
        left = x + gut;
        shown = Math.max(1, (int) ((h - 5) / lh));
        room = Math.max(40, (int) ((w - gut - 9) / u));
        layout();
        if (follow) {
            int at = rowOf(caret);
            if (at < top) top = at;
            if (at >= top + shown) top = at - shown + 1;
            follow = false;
        }
        top = Math.max(0, Math.min(top, rows.size() - shown));
        RecipesView.pane(g, x, y, w, h);
        g.clip(x + 1, y + 1, w - 2, h - 2);
        g.rect(x + 1, y + 1, gut - 1, h - 2, 0x262626);
        List<Integer> f = found();
        int colored = -1;
        int[] colors = null;
        for (int i = 0; i < shown && top + i < rows.size(); i++) {
            Row r = rows.get(top + i);
            double ly = ty + i * lh;
            if (r.line == wrong) g.rect(x + gut, ly - 1.5 * u, w - gut - 1, lh, 0x3A2020);
            if (r.first) {
                String no = String.valueOf(r.line + 1);
                g.text(no, x + gut - 2 - g.wide(no, g.small), ly, r.line == wrong ? 0xFF6B6B : 0x5E5E5E, g.small);
                if (folds.contains(r.line) || foldable(r.line)) g.text(folds.contains(r.line) ? "+" : "-", x + 2, ly, 0x9A9A9A, g.small);
            }
            double sx = tx + r.indent * u;
            boolean soft = top + i + 1 < rows.size() && rows.get(top + i + 1).line == r.line;
            for (int m : f) {
                int a = Math.max(m, r.from), b = Math.min(m + find.length(), r.to);
                if (a < b) g.rect(sx + width(r.from, a) * u, ly - 1.5 * u, width(a, b) * u, lh, 0x5E4C1C);
            }
            int a = Math.max(from(), r.from), b = Math.min(to(), r.to);
            if (from() != to() && a <= b && (a < b || to() > r.to && from() <= r.to)) {
                g.rect(sx + width(r.from, a) * u, ly - 1.5 * u, width(a, b) * u + (to() > r.to && !soft ? 2 : 0), lh, 0x2B4F77);
            }
            if (colored != r.line) {
                colored = r.line;
                // A line of a minified file is as long as the file; it stays plain.
                int length = end(r.line) - start(r.line);
                colors = length > 4000 ? null : Syntax.colors(language, s.substring(start(r.line), end(r.line)));
            }
            double cx = sx;
            for (int p = r.from; p < r.to; ) {
                int c = colors == null ? Syntax.TEXT : colors[p - start(r.line)], q = p;
                while (q < r.to && s.charAt(q) != '\t' && s.charAt(q) != '\r' && (colors == null ? Syntax.TEXT : colors[q - start(r.line)]) == c) q++;
                if (q == p) {
                    cx += advance(s.charAt(p)) * u;
                    p++;
                } else {
                    cx += g.text(s.substring(p, q), cx, ly, c, g.small);
                    p = q;
                }
            }
            if (r.folded > 0) g.text(" ... " + r.folded + RecipesView.tr(" lines", " стр."), cx, ly, 0x8C8C8C, g.small);
            if (focus && !locked && rowOf(caret) == top + i && System.currentTimeMillis() / 400 % 2 == 0) g.rect(sx + width(r.from, caret) * u, ly - 1.5 * u, 1, lh, 0xD0D0D0);
        }
        g.unclip();
        if (rows.size() > shown) {
            double th = Math.max(12, (h - 2) * shown / rows.size());
            g.rect(x + w - 4, y + 1 + (h - 2 - th) * top / (rows.size() - shown), 3, th, 0x5E5E5E);
        }
    }
}
