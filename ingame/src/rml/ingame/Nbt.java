package rml.ingame;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** The NBT section: SNBT text and tree of one built-in sample item. Reads nothing from the game yet. */
final class Nbt {
    private static final int BG = 0x1B1B1B, HEAD = 0x303030, GUTTER = 0x262626, NUMBER = 0x5E5E5E, TEXT = 0xD8D8D8, DIM = 0x8C8C8C,
            KEY = 0x8FC7FF, STR = 0xA5D68A, NUM = 0xF0B866, PUNCT = 0x9A9A9A, ROW = 0x292929;
    static final String FILE = "diamond_sword";
    static final String[][] ITEM = {{"Клинок", "55FFFF"}, {"Sharpness V", "AAAAAA"}, {"Unbreaking III", "AAAAAA"},
            {"Бьёт дважды под дождём", "AA00AA"}, {"", "FFFFFF"}, {"When in Main Hand:", "AAAAAA"}, {" 12 Attack Damage", "00AA00"},
            {"Пример, не предмет из игры", "555555"}};

    private static final class Num {
        final String text;
        final char type;
        Num(String text, char type) { this.text = text; this.type = type; }
    }

    private static final class Line {
        int depth, size;
        /** Set for a block that can fold. */
        String path;
        String name, value;
        char type;
        boolean shut, closing;
        final List<Object[]> parts = new ArrayList<>();
    }

    private final Object item = sample();
    private final Set<String> folded = new HashSet<>();
    private final int[] scroll = new int[2];
    private int max;
    /** 0 code, 1 tree */
    private int view;

    private static Map<String, Object> map(Object... kv) {
        Map<String, Object> m = new LinkedHashMap<>();
        for (int i = 0; i < kv.length; i += 2) m.put((String) kv[i], kv[i + 1]);
        return m;
    }

    private static List<Object> list(Object... v) { return new ArrayList<>(java.util.Arrays.asList(v)); }

    private static Object sample() {
        return map("id", "minecraft:diamond_sword", "count", new Num("1", 'I'), "components", map(
                "minecraft:custom_name", "{\"text\":\"Клинок\",\"color\":\"aqua\"}",
                "minecraft:lore", list("{\"text\":\"Бьёт дважды под дождём\"}"),
                "minecraft:enchantments", map("levels", map("minecraft:sharpness", new Num("5", 'I'), "minecraft:unbreaking", new Num("3", 'I'))),
                "minecraft:attribute_modifiers", map("modifiers", list(map("id", "minecraft:base_attack_damage", "type", "minecraft:attack_damage",
                        "amount", new Num("11.0d", 'D'), "operation", "add_value", "slot", "mainhand"))),
                "minecraft:item_model", "example:storm_blade",
                "minecraft:damage", new Num("120", 'I'),
                "minecraft:custom_data", map("example:owner", "Player", "charges", new Num("3b", 'B'))));
    }

    private static String quote(String s) { return s.indexOf('"') >= 0 ? "'" + s + "'" : '"' + s + '"'; }

    private void walk(List<Line> out, String key, String name, Object v, int depth, String path, boolean last) {
        Line l = new Line();
        l.depth = depth;
        l.name = name;
        out.add(l);
        if (key != null) {
            l.parts.add(new Object[] {key.matches("[A-Za-z0-9_.+-]+") ? key : quote(key), KEY});
            l.parts.add(new Object[] {": ", PUNCT});
        }
        String tail = last ? "" : ",";
        if (v instanceof String || v instanceof Num) {
            boolean s = v instanceof String;
            l.type = s ? 'S' : ((Num) v).type;
            l.value = s ? (String) v : ((Num) v).text;
            l.parts.add(new Object[] {s ? quote(l.value) : l.value, s ? STR : NUM});
            l.parts.add(new Object[] {tail, PUNCT});
            return;
        }
        boolean isList = v instanceof List;
        Map<String, Object> m = new LinkedHashMap<>();
        if (isList) for (Object o : (List<?>) v) m.put("#" + (m.size() + 1), o);
        else for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) m.put((String) e.getKey(), e.getValue());
        l.path = path;
        l.size = m.size();
        l.shut = folded.contains(path);
        l.parts.add(new Object[] {isList ? "[" : "{", PUNCT});
        if (l.shut) {
            l.parts.add(new Object[] {" " + l.size + " ", DIM});
            l.parts.add(new Object[] {(isList ? "]" : "}") + tail, PUNCT});
            return;
        }
        int i = 0;
        for (Map.Entry<String, Object> e : m.entrySet()) {
            walk(out, isList ? null : e.getKey(), e.getKey(), e.getValue(), depth + 1, path + "/" + e.getKey(), ++i == m.size());
        }
        Line end = new Line();
        end.depth = depth;
        end.closing = true;
        end.parts.add(new Object[] {(isList ? "]" : "}") + tail, PUNCT});
        out.add(end);
    }

    void wheel(int lines) { scroll[view] = Math.max(0, Math.min(max, scroll[view] + lines)); }

    void draw(Ui c, double wx, double wy, double ww, double wh) {
        int px = c.small;
        double u = px / (double) c.scale, lh = 10 * u, headH = Math.ceil(9 * u + 6);
        c.rect(wx, wy, ww, wh, 0x373737);
        c.rect(wx + 1, wy + 1, ww - 1, wh - 1, 0x4A4A4A);
        c.rect(wx + 1, wy + 1, ww - 2, wh - 2, BG);
        c.rect(wx + 1, wy + 1, ww - 2, headH, HEAD);
        double ty = wy + 1 + Math.floor((headH - 7 * u) / 2), tx = wx + 5;
        String[] tabs = {"Code", "Tree"};
        for (int i = 0; i < 2; i++) {
            final int id = i;
            double w = c.wide(tabs[i], px) + 8;
            if (view == i) c.rect(tx - 4, wy + 1, w, headH, BG);
            c.text(tabs[i], tx, ty, view == i ? TEXT : DIM, px);
            c.zone(tx - 4, wy + 1, w, headH, () -> view = id);
            tx += w;
        }
        boolean code = view == 0;
        List<Line> list = new ArrayList<>();
        walk(list, null, FILE, item, 0, "", true);
        if (!code) list.removeIf(l -> l.closing);
        String status = list.size() + (code ? " lines" : " entries"), title = FILE + ".snbt";
        double statusX = wx + ww - 5 - c.wide(status, px), titleW = c.wide(title, px), titleX = wx + (ww - titleW) / 2;
        c.text(status, statusX, ty, DIM, px);
        if (titleX > tx + 4 && titleX + titleW < statusX - 4) {
            c.text(title, titleX, ty, TEXT, px);
            c.zone(titleX, wy + 1, titleW, headH, null, ITEM);
        }

        double top = wy + 1 + headH, bodyH = wh - 2 - headH, gut = code ? 24 * u + 4 : 0;
        int shown = (int) Math.floor((bodyH - 3 * u) / lh);
        max = Math.max(0, list.size() - shown);
        int from = scroll[view] = Math.min(scroll[view], max);
        double right = wx + ww - (max > 0 ? 6 : 3);
        c.clip(wx + 1, top, ww - 2, bodyH);
        if (code) c.rect(wx + 1, top, gut, bodyH, GUTTER);
        for (int i = 0; i < shown && from + i < list.size(); i++) {
            Line l = list.get(from + i);
            double y = top + 3 * u + i * lh;
            if (c.over(wx + 1, y - u, ww - 2, lh)) c.rect(wx + 1 + gut, y - u, ww - 2 - gut, lh, ROW);
            if (l.path != null) c.zone(wx + 1, y - u, ww - 2, lh, () -> { if (!folded.remove(l.path)) folded.add(l.path); });
            if (code) {
                String no = String.valueOf(from + i + 1);
                c.text(no, wx + 3 + 14 * u - c.wide(no, px), y, NUMBER, px);
                if (l.path != null) c.text(l.shut ? "+" : "-", wx + 18 * u + 2, y, DIM, px);
                double x = wx + gut + 4 + l.depth * 10 * u;
                for (Object[] p : l.parts) x = fit(c, (String) p[0], x, y, (Integer) p[1], right);
            } else {
                double x = wx + 6 + l.depth * 12 * u;
                for (int d = 0; d < l.depth; d++) c.rect(wx + 6 + d * 12 * u + 2 * u, y - u, u, lh, 0x3A3A3A);
                boolean block = l.path != null;
                c.text(block ? l.shut ? "+" : "-" : String.valueOf(l.type), x, y, block ? TEXT : l.type == 'S' ? STR : NUM, px);
                x = fit(c, l.name, x + 10 * u, y, KEY, right) + 6 * u;
                fit(c, block ? String.valueOf(l.size) : l.value, x, y, block ? DIM : TEXT, right);
            }
        }
        if (max > 0) {
            double h = Math.max(12, bodyH * shown / list.size());
            c.rect(wx + ww - 4, top, 3, bodyH, GUTTER);
            c.rect(wx + ww - 4, top + (bodyH - h) * from / max, 3, h, NUMBER);
        }
        c.unclip();
    }

    /** Draws up to {@code right}, ending a cut text with dots; returns the new x. */
    private static double fit(Ui c, String s, double x, double y, int color, double right) {
        if (x >= right || s.isEmpty()) return x;
        if (x + c.wide(s, c.small) <= right) return x + c.text(s, x, y, color, c.small);
        double dots = c.wide("...", c.small);
        int n = s.length();
        while (n > 0 && x + c.wide(s.substring(0, n), c.small) + dots > right) n--;
        x += c.text(s.substring(0, n), x, y, color, c.small);
        if (x + dots <= right) c.text("...", x, y, DIM, c.small);
        return right;
    }
}
