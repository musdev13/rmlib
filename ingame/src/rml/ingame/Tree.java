package rml.ingame;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** The data of one item as a tree that folds; for reading only. */
final class Tree {
    private static final int GUTTER = 0x262626, NUMBER = 0x5E5E5E, TEXT = 0xD8D8D8, DIM = 0x8C8C8C, KEY = 0x8FC7FF, STR = 0xA5D68A, NUM = 0xF0B866, ROW = 0x292929;

    private static final class Line {
        int depth, size;
        /** Set for a block that can fold. */
        String path;
        String name, value;
        char type;
        boolean shut;
    }

    private final Set<String> folded = new HashSet<>();
    private int scroll, max;

    private void walk(List<Line> out, String name, Object v, int depth, String path) {
        Line l = new Line();
        l.depth = depth;
        l.name = name;
        l.type = Character.toUpperCase(Snbt.type(v));
        out.add(l);
        if (!(v instanceof Map) && !(v instanceof List)) {
            l.value = v instanceof String ? (String) v : v instanceof Snbt.Num ? ((Snbt.Num) v).text : Snbt.line(v);
            return;
        }
        Map<String, Object> m = new LinkedHashMap<>();
        if (v instanceof List) for (Object o : (List<?>) v) m.put("#" + (m.size() + 1), o);
        else for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) m.put((String) e.getKey(), e.getValue());
        l.path = path;
        l.size = m.size();
        l.shut = folded.contains(path);
        if (!l.shut) for (Map.Entry<String, Object> e : m.entrySet()) walk(out, e.getKey(), e.getValue(), depth + 1, path + "/" + e.getKey());
    }

    void wheel(int notches) { scroll -= notches * 2; }

    /** @return the number of entries */
    int draw(Ui c, String root, Object item, double wx, double wy, double ww, double wh) {
        int px = c.small;
        double u = px / (double) c.scale, lh = 10 * u;
        RecipesView.pane(c, wx, wy, ww, wh);
        List<Line> list = new ArrayList<>();
        walk(list, root, item, 0, "");
        int shown = Math.max(1, (int) Math.floor((wh - 2 - 3 * u) / lh));
        max = Math.max(0, list.size() - shown);
        scroll = Math.max(0, Math.min(scroll, max));
        double right = wx + ww - (max > 0 ? 6 : 3);
        c.clip(wx + 1, wy + 1, ww - 2, wh - 2);
        for (int i = 0; i < shown && scroll + i < list.size(); i++) {
            Line l = list.get(scroll + i);
            double y = wy + 1 + 3 * u + i * lh, x = wx + 6 + l.depth * 12 * u;
            if (c.over(wx + 1, y - u, ww - 2, lh)) c.rect(wx + 1, y - u, ww - 2, lh, ROW);
            if (l.path != null) c.zone(wx + 1, y - u, ww - 2, lh, () -> { if (!folded.remove(l.path)) folded.add(l.path); });
            for (int d = 0; d < l.depth; d++) c.rect(wx + 6 + d * 12 * u + 2 * u, y - u, u, lh, 0x3A3A3A);
            boolean block = l.path != null;
            c.text(block ? l.shut ? "+" : "-" : String.valueOf(l.type).replace("\"", "T"), x, y, block ? TEXT : l.type == '"' ? STR : NUM, px);
            x = fit(c, l.name, x + 10 * u, y, KEY, right) + 6 * u;
            fit(c, block ? String.valueOf(l.size) : l.value, x, y, block ? DIM : TEXT, right);
        }
        if (max > 0) {
            double h = Math.max(12, (wh - 2) * shown / list.size());
            c.rect(wx + ww - 4, wy + 1, 3, wh - 2, GUTTER);
            c.rect(wx + ww - 4, wy + 1 + (wh - 2 - h) * scroll / max, 3, h, NUMBER);
        }
        c.unclip();
        return list.size();
    }

    /** Draws up to {@code right}, ending a cut text with dots; returns the new x. */
    private static double fit(Ui c, String s, double x, double y, int color, double right) {
        if (x >= right || s.isEmpty()) return x;
        if (x + c.wide(s, c.small) <= right) return x + c.text(s, x, y, color, c.small);
        double dots = c.wide("...", c.small);
        // More letters than fit in any case need no measuring.
        int n = Math.min(s.length(), (int) ((right - x) * c.scale / c.small) + 1);
        while (n > 0 && x + c.wide(s.substring(0, n), c.small) + dots > right) n--;
        x += c.text(s.substring(0, n), x, y, color, c.small);
        if (x + dots <= right) c.text("...", x, y, DIM, c.small);
        return right;
    }
}
