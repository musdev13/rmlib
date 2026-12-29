package rml.ingame;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Item pictures from the running game's files: flat ones, cells of the old sheets, and blocks drawn from their model as
 * the inventory shows them. Pure software, so that no game code runs and no GL state is needed.
 */
final class Icons {
    private static final String TEX = "assets/minecraft/textures/";

    /** A picture: either flat layers or boxes to draw. */
    static final class Icon {
        final List<String> flat = new ArrayList<>();
        final List<Integer> tints = new ArrayList<>();
        final List<Box> boxes = new ArrayList<>();
        /** Unresolved model: item id and model name. */
        String id, model;
        double[] turn = {30, 225, 0}, shift = {0, 0, 0}, scale = {.625, .625, .625};
        boolean lit = true;
    }

    static final class Face {
        String tex;
        /** In sixteenths of the picture; null for the part that matches the box. */
        double[] uv;
        int turn, tint = 0xFFFFFF;
    }

    static final class Box {
        final double[] from, to;
        /** down, up, north, south, west, east */
        final Face[] faces = new Face[6];
        double[] origin;
        int axis;
        double angle;
        boolean rescale;

        Box(double... c) {
            from = new double[] {c[0], c[1], c[2]};
            to = new double[] {c[3], c[4], c[5]};
        }

        Box all(String top, String front, String side) {
            String[] t = {top, top, front, side, side, side};
            for (int i = 0; i < 6; i++) face(i, t[i]);
            return this;
        }

        Box face(int i, String tex, double... uv) {
            faces[i] = new Face();
            faces[i].tex = tex;
            if (uv.length > 0) faces[i].uv = uv;
            return this;
        }
    }

    private static final String[] SIDES = {"down", "up", "north", "south", "west", "east"};

    private final Map<String, Png> pictures = new HashMap<>();

    // Descriptions made on the game thread

    static Icon flat(String tex, int tint) {
        Icon i = new Icon();
        i.flat.add(tex);
        i.tints.add(tint);
        return i;
    }

    static Icon model(String id, String model) {
        Icon i = new Icon();
        i.id = id;
        i.model = model;
        return i;
    }

    /** Block shapes of 1.7 and older that the inventory shows as solid. */
    static boolean solid(int shape) { return " 0 10 11 13 16 21 22 26 27 31 32 34 35 39 ".contains(" " + shape + " "); }

    /** @param t pictures of the top, the front and the side; @param b the block's box from 0 to 1 */
    static Icon block(int id, int shape, String[] t, double[] b) {
        Icon i = new Icon();
        double[][] parts = {{b[0] * 16, b[1] * 16, b[2] * 16, b[3] * 16, b[4] * 16, b[5] * 16}};
        if (shape == 22) {
            chest(i, id == 130 ? "ender" : id == 146 ? "trapped" : "normal");
            return i;
        }
        // These get their inventory shape from a call that would change the block, so it is written out here.
        if (id == 77 || id == 143) parts = new double[][] {{5, 6, 6, 11, 10, 10}};
        if (id == 96) parts = new double[][] {{0, 6.5, 0, 16, 9.5, 16}};
        if (shape == 10) parts = new double[][] {{0, 0, 0, 16, 8, 16}, {8, 8, 0, 16, 16, 16}};
        if (shape == 11) parts = new double[][] {{6, 0, 0, 10, 16, 4}, {6, 0, 12, 10, 16, 16}, {7, 12, -2, 9, 15, 18}, {7, 5, -2, 9, 8, 18}};
        if (shape == 21) parts = new double[][] {{7, 5, 0, 9, 16, 2}, {7, 5, 14, 9, 16, 16}, {7, 6, 2, 9, 9, 14}, {7, 12, 2, 9, 15, 14}, {7, 9, 6, 9, 12, 10}};
        if (shape == 32) parts = new double[][] {{4, 0, 4, 12, 16, 12}, {5, 0, 0, 11, 13, 16}};
        if (shape == 10 || shape == 11 || shape == 21 || shape == 32) i.turn = new double[] {30, 135, 0};
        for (double[] p : parts) i.boxes.add(new Box(p).all(t[0], t[1], t[2]));
        return i;
    }

    // Drawing, on the worker thread

    /** The picture at size x size pixels, or null if it cannot be made. */
    Png draw(Object icon, int size) {
        if (!(icon instanceof Icon)) return null;
        Icon i = (Icon) icon;
        try {
            if (i.model != null && !resolve(i)) return null;
            Png p = i.boxes.isEmpty() ? layers(i, size) : solid(i, size);
            return p == null || p.blank() ? null : p;
        } catch (IOException | RuntimeException e) {
            Hooks.debug("cannot draw " + i.id + " " + i.model + " " + i.flat + ": " + e);
            return null;
        }
    }

    private Png layers(Icon i, int size) {
        Png out = new Png(size, size);
        for (int n = 0; n < i.flat.size(); n++) {
            Png p = picture(i.flat.get(n));
            if (p == null) return null;
            for (int y = 0; y < size; y++) for (int x = 0; x < size; x++) {
                int c = p.px[y * p.h / size * p.w + x * p.w / size];
                if (c >>> 24 > 20) out.px[y * size + x] = over(shade(c, n < i.tints.size() ? i.tints.get(n) : 0xFFFFFF, 1), out.px[y * size + x]);
            }
        }
        return out;
    }

    private static int over(int c, int under) {
        int a = c >>> 24;
        if (a == 255 || under >>> 24 == 0) return c;
        int out = 0xFF000000;
        for (int s = 0; s <= 16; s += 8) out |= ((c >> s & 255) * a + (under >> s & 255) * (255 - a)) / 255 << s;
        return out;
    }

    private static int shade(int c, int tint, double light) {
        int out = c & 0xFF000000;
        for (int s = 0; s <= 16; s += 8) out |= (int) ((c >> s & 255) * (tint >> s & 255) / 255 * light) << s;
        return out;
    }

    private Png picture(String name) {
        if (pictures.containsKey(name)) return pictures.get(name);
        Png p = null;
        int cell = name.indexOf('#');
        if (cell > 0) {
            Png sheet = picture(name.startsWith("terrain") ? "/terrain.png" : "/gui/items.png");
            int n = Integer.parseInt(name.substring(cell + 1)), s = sheet == null ? 0 : sheet.w / 16;
            if (sheet != null && n >= 0 && n < 256) p = sheet.crop(n % 16 * s, n / 16 * s, s, s);
        } else if (name.startsWith("/")) {
            p = Art.png(name.substring(1));
        } else if (name.startsWith("block:") || name.startsWith("item:")) {
            String n = name.substring(name.indexOf(':') + 1);
            String[] dirs = name.startsWith("block:") ? new String[] {"blocks", "items"} : new String[] {"items", "blocks"};
            n = n.substring(n.indexOf(':') + 1);
            p = Art.png(TEX + dirs[0] + "/" + n + ".png", "textures/" + dirs[0] + "/" + n + ".png", TEX + dirs[1] + "/" + n + ".png", "textures/" + dirs[1] + "/" + n + ".png");
        } else {
            int c = name.indexOf(':');
            p = Art.png("assets/" + (c < 0 ? "minecraft" : name.substring(0, c)) + "/textures/" + name.substring(c + 1) + ".png");
        }
        // Animated pictures keep their frames below each other.
        if (p != null && p.h > p.w && p.h % p.w == 0) p = p.crop(0, 0, p.w, p.w);
        pictures.put(name, p);
        return p;
    }

    // Model files

    private static Object json(String kind, String name) throws IOException {
        int c = name.indexOf(':');
        String text = Art.text("assets/" + (c < 0 ? "minecraft" : name.substring(0, c)) + "/" + kind + "/" + name.substring(c + 1) + ".json");
        return text == null ? null : Json.parse(text);
    }

    private boolean resolve(Icon i) throws IOException {
        String name = i.model;
        i.model = null;
        List<Object> tints = null;
        Object item = Json.get(json("items", name), "model");
        if (item != null) {
            Object leaf = leaf(item);
            if ("special".equals(kind(leaf))) return special(i, leaf);
            name = Json.str(Json.get(leaf, "model"));
            tints = Json.list(Json.get(leaf, "tints"));
            if (name == null) return false;
        } else if (name.indexOf('/') < 0) {
            int c = name.indexOf(':');
            name = name.substring(0, c + 1) + "item/" + name.substring(c + 1);
        }

        Map<String, String> tex = new HashMap<>();
        List<Object> elements = null;
        Object gui = null, light = null;
        String at = name;
        boolean generated = false;
        for (int depth = 0; at != null && depth < 16; depth++) {
            String bare = at.substring(at.indexOf(':') + 1);
            if (bare.startsWith("builtin/")) {
                generated = bare.equals("builtin/generated");
                break;
            }
            Object m = json("models", at);
            if (m == null) return false;
            Map<String, Object> t = Json.map(Json.get(m, "textures"));
            if (t != null) for (Map.Entry<String, Object> e : t.entrySet()) {
                String v = Json.str(e.getValue() instanceof Map ? Json.get(e.getValue(), "sprite") : e.getValue());
                if (v != null) tex.putIfAbsent(e.getKey(), v);
            }
            if (elements == null) elements = Json.list(Json.get(m, "elements"));
            if (gui == null) gui = Json.get(Json.get(m, "display"), "gui");
            if (light == null) light = Json.get(m, "gui_light");
            at = Json.str(Json.get(m, "parent"));
        }
        if (gui != null) {
            i.turn = three(Json.get(gui, "rotation"), 0);
            i.shift = three(Json.get(gui, "translation"), 0);
            i.scale = three(Json.get(gui, "scale"), 1);
        } else {
            i.turn = new double[3];
            i.scale = new double[] {1, 1, 1};
        }
        i.lit = !"front".equals(light);
        if (elements == null) {
            if (!generated) return entity(i);
            for (int n = 0; tex.containsKey("layer" + n); n++) {
                i.flat.add(follow(tex, "#layer" + n));
                i.tints.add(tint(tints, n, i.id));
            }
            return !i.flat.isEmpty();
        }
        for (Object e : elements) {
            double[] f = three(Json.get(e, "from"), 0), t = three(Json.get(e, "to"), 0);
            Box b = new Box(f[0], f[1], f[2], t[0], t[1], t[2]);
            Object r = Json.get(e, "rotation");
            if (Json.str(Json.get(r, "axis")) != null) {
                b.origin = three(Json.get(r, "origin"), 8);
                b.axis = "xyz".indexOf(Json.str(Json.get(r, "axis")));
                b.angle = Json.num(Json.get(r, "angle"), 0);
                b.rescale = Boolean.TRUE.equals(Json.get(r, "rescale"));
            }
            for (int s = 0; s < 6; s++) {
                Object face = Json.get(Json.get(e, "faces"), SIDES[s]);
                String ref = Json.str(Json.get(face, "texture"));
                if (ref == null) continue;
                b.face(s, follow(tex, ref));
                List<Object> uv = Json.list(Json.get(face, "uv"));
                if (uv != null) b.faces[s].uv = new double[] {Json.num(uv.get(0), 0), Json.num(uv.get(1), 0), Json.num(uv.get(2), 16), Json.num(uv.get(3), 16)};
                b.faces[s].turn = (int) Json.num(Json.get(face, "rotation"), 0) / 90 & 3;
                int n = (int) Json.num(Json.get(face, "tintindex"), -1);
                if (n >= 0) b.faces[s].tint = tint(tints, n, i.id);
            }
            i.boxes.add(b);
        }
        return !i.boxes.isEmpty();
    }

    private static String kind(Object o) {
        String t = Json.str(Json.get(o, "type"));
        return t == null ? "" : t.substring(t.indexOf(':') + 1);
    }

    /** Since 1.21.4 a picture may depend on state; the undamaged, unused, everyday case is taken. */
    private static Object leaf(Object m) {
        for (int depth = 0; depth < 16; depth++) {
            Object next;
            switch (kind(m)) {
                case "select": case "range_dispatch": next = Json.get(m, "fallback"); break;
                case "condition": next = Json.get(m, "on_false"); break;
                case "composite": next = Json.list(Json.get(m, "models")).get(0); break;
                default: return m;
            }
            if (next == null) {
                List<Object> l = Json.list(Json.get(m, kind(m).equals("select") ? "cases" : "entries"));
                next = l == null || l.isEmpty() ? null : Json.get(l.get(0), "model");
            }
            if (next == null) return m;
            m = next;
        }
        return m;
    }

    private static double[] three(Object o, double other) {
        List<Object> l = Json.list(o);
        double[] d = {other, other, other};
        for (int i = 0; l != null && i < 3 && i < l.size(); i++) d[i] = Json.num(l.get(i), other);
        return d;
    }

    private static String follow(Map<String, String> tex, String ref) {
        for (int i = 0; ref != null && i < 16; i++) {
            if (!ref.startsWith("#") && !tex.containsKey(ref)) return ref;
            ref = tex.get(ref.startsWith("#") ? ref.substring(1) : ref);
        }
        return "missing";
    }

    /** Colours the game multiplies in; before 1.21.4 they were in its code, not in files. */
    private static int tint(List<Object> tints, int n, String id) {
        if (tints != null) {
            if (n >= tints.size()) return 0xFFFFFF;
            Object t = tints.get(n);
            if (kind(t).equals("grass")) return 0x7CBD6B;
            return (int) Json.num(Json.get(t, "value"), Json.num(Json.get(t, "default"), -1)) & 0xFFFFFF;
        }
        if (id == null) return 0xFFFFFF;
        String s = id.substring(id.indexOf(':') + 1);
        if (n == 0 && s.startsWith("leather_")) return 0xA06540;
        if (n == 0 && s.equals("spruce_leaves")) return 0x619961;
        if (n == 0 && s.equals("birch_leaves")) return 0x80A755;
        if (n == 0 && (s.contains("leaves") || s.equals("vine"))) return 0x48B518;
        if (n == 0 && (s.contains("grass") || s.contains("fern"))) return 0x7CBD6B;
        return 0xFFFFFF;
    }

    // Things the game draws with code instead of a model

    private boolean special(Icon i, Object leaf) throws IOException {
        Object m = Json.get(leaf, "model");
        String t = Json.str(Json.get(m, "texture"));
        if (t != null) t = t.substring(t.indexOf(':') + 1);
        i.turn = new double[] {30, 45, 0};
        if (kind(m).equals("chest") && t != null) return chest(i, t);
        if (kind(m).equals("shulker_box") && t != null) return shulker(i, t);
        return false;
    }

    private boolean entity(Icon i) {
        String s = i.id.substring(i.id.indexOf(':') + 1);
        i.turn = new double[] {30, 45, 0};
        i.shift = new double[3];
        i.scale = new double[] {.625, .625, .625};
        if (s.equals("chest") || s.equals("trapped_chest") || s.equals("ender_chest")) return chest(i, s.equals("chest") ? "normal" : s.substring(0, s.indexOf('_')));
        if (s.endsWith("shulker_box")) return shulker(i, s.equals("shulker_box") ? "shulker" : "shulker_" + s.substring(0, s.length() - 12));
        return false;
    }

    /** The chest's picture is laid out for a box model; since 1.15 it lies upside down in the file. */
    private static boolean chest(Icon i, String name) {
        boolean now = Art.exists(TEX + "entity/chest/normal_left.png");
        String t = Art.exists(TEX + "entity/chest/" + name + ".png") ? "entity/chest/" + name : "/item/" + (name.equals("ender") ? "enderchest" : name.equals("trapped") ? "largechest" : "chest") + ".png";
        if (t.startsWith("/") && name.equals("trapped")) t = "/item/chest.png";
        i.turn = new double[] {30, 45, 0};
        // Quarter units: the picture is 64 wide and uv counts sixteenths.
        Box low = new Box(1, 0, 1, 15, 10, 15), lid = new Box(1, 10, 1, 15, 14, 15), lock = new Box(7, 7, 15, 9, 11, 16);
        if (now) {
            low.face(3, t, 14, 10.75, 10.5, 8.25).face(4, t, 3.5, 10.75, 0, 8.25);
            lid.face(3, t, 14, 4.75, 10.5, 3.5).face(4, t, 3.5, 4.75, 0, 3.5).face(1, t, 7, 3.5, 10.5, 0);
            lock.face(3, t, 1.5, 1.25, 1, .25).face(4, t, .25, 1.25, 0, .25).face(1, t, .75, .25, 1.25, 0);
        } else {
            low.face(3, t, 3.5, 8.25, 7, 10.75).face(4, t, 0, 8.25, 3.5, 10.75);
            lid.face(3, t, 3.5, 3.5, 7, 4.75).face(4, t, 0, 3.5, 3.5, 4.75).face(1, t, 3.5, 0, 7, 3.5);
            lock.face(3, t, .25, .25, .75, 1.25).face(4, t, 0, .25, .25, 1.25).face(1, t, .25, 0, .75, .25);
        }
        i.boxes.add(low);
        i.boxes.add(lid);
        i.boxes.add(lock);
        return true;
    }

    private static boolean shulker(Icon i, String name) {
        String t = "entity/shulker/" + name;
        i.boxes.add(new Box(0, 0, 0, 16, 4, 16).face(3, t, 4, 12, 8, 13).face(4, t, 0, 12, 4, 13));
        i.boxes.add(new Box(0, 4, 0, 16, 16, 16).face(3, t, 4, 4, 8, 7).face(4, t, 0, 4, 4, 7).face(1, t, 4, 0, 8, 4));
        return true;
    }

    // Boxes to pixels

    /** The corner of a face where its picture's (0,0), (1,0) and (0,1) lie; 0 and 1 choose from and to. */
    private static final int[][][] CORNERS = {
        {{0, 0, 1}, {1, 0, 1}, {0, 0, 0}}, {{0, 1, 0}, {1, 1, 0}, {0, 1, 1}}, {{1, 1, 0}, {0, 1, 0}, {1, 0, 0}},
        {{0, 1, 1}, {1, 1, 1}, {0, 0, 1}}, {{0, 1, 0}, {0, 1, 1}, {0, 0, 0}}, {{1, 1, 1}, {1, 1, 0}, {1, 0, 1}}};

    private static double[] uv(int side, double[] a, double[] b) {
        switch (side) {
            case 0: return new double[] {a[0], 16 - b[2], b[0], 16 - a[2]};
            case 1: return new double[] {a[0], a[2], b[0], b[2]};
            case 2: return new double[] {16 - b[0], 16 - b[1], 16 - a[0], 16 - a[1]};
            case 3: return new double[] {a[0], 16 - b[1], b[0], 16 - a[1]};
            case 4: return new double[] {a[2], 16 - b[1], b[2], 16 - a[1]};
            default: return new double[] {16 - b[2], 16 - b[1], 16 - a[2], 16 - a[1]};
        }
    }

    private static void turn(double[] p, int axis, double angle) {
        double r = Math.toRadians(angle), c = Math.cos(r), s = Math.sin(r);
        int a = (axis + 1) % 3, b = (axis + 2) % 3;
        double x = p[a], y = p[b];
        p[a] = x * c - y * s;
        p[b] = x * s + y * c;
    }

    private Png solid(Icon icon, int size) {
        Png out = new Png(size, size);
        double[] depth = new double[size * size];
        java.util.Arrays.fill(depth, -1e9);
        for (Box b : icon.boxes) for (int side = 0; side < 6; side++) {
            Face f = b.faces[side];
            Png tex = f == null ? null : picture(f.tex);
            if (tex == null) continue;
            double[][] p = new double[3][];
            for (int i = 0; i < 3; i++) {
                double[] v = new double[3];
                for (int k = 0; k < 3; k++) v[k] = CORNERS[side][i][k] == 0 ? b.from[k] : b.to[k];
                if (b.origin != null) {
                    double grow = b.rescale ? 1 / Math.cos(Math.toRadians(b.angle)) : 1;
                    for (int k = 0; k < 3; k++) v[k] -= b.origin[k];
                    turn(v, b.axis, b.angle);
                    for (int k = 0; k < 3; k++) v[k] = v[k] * (k == b.axis ? 1 : grow) + b.origin[k];
                }
                for (int k = 0; k < 3; k++) v[k] = (v[k] / 16 - .5) * icon.scale[k];
                for (int k = 2; k >= 0; k--) turn(v, k, icon.turn[k]);
                for (int k = 0; k < 3; k++) v[k] += icon.shift[k] / 16;
                p[i] = new double[] {(.5 + v[0]) * size, (.5 - v[1]) * size, v[2] * size};
            }
            double ax = p[1][0] - p[0][0], ay = p[1][1] - p[0][1], bx = p[2][0] - p[0][0], by = p[2][1] - p[0][1], det = ax * by - ay * bx;
            // Edge-on, or seen from behind.
            if (det < 1e-6) continue;
            double az = p[1][2] - p[0][2], bz = p[2][2] - p[0][2];
            double nx = ay * bz - az * by, ny = az * bx - ax * bz, len = Math.sqrt(nx * nx + ny * ny + det * det);
            double light = !icon.lit || det / len > .95 ? 1 : Math.abs(ny / len) > .6 ? 1 : nx < 0 ? .8 : .6;
            double[] uv = f.uv != null ? f.uv : uv(side, b.from, b.to);
            int x0 = (int) Math.max(0, Math.floor(p[0][0] + Math.min(0, ax) + Math.min(0, bx)));
            int x1 = (int) Math.min(size - 1, Math.ceil(p[0][0] + Math.max(0, ax) + Math.max(0, bx)));
            int y0 = (int) Math.max(0, Math.floor(p[0][1] + Math.min(0, ay) + Math.min(0, by)));
            int y1 = (int) Math.min(size - 1, Math.ceil(p[0][1] + Math.max(0, ay) + Math.max(0, by)));
            for (int y = y0; y <= y1; y++) for (int x = x0; x <= x1; x++) {
                double dx = x + .5 - p[0][0], dy = y + .5 - p[0][1];
                double s = (dx * by - dy * bx) / det, t = (ax * dy - ay * dx) / det;
                if (s < -1e-3 || t < -1e-3 || s > 1 + 1e-3 || t > 1 + 1e-3) continue;
                double z = p[0][2] + s * az + t * bz;
                if (z <= depth[y * size + x] + 1e-6) continue;
                double u = s, v = t;
                if (f.turn == 1) { u = t; v = 1 - s; }
                else if (f.turn == 2) { u = 1 - s; v = 1 - t; }
                else if (f.turn == 3) { u = 1 - t; v = s; }
                int tx = (int) Math.floor((uv[0] + (uv[2] - uv[0]) * Math.min(.9999, Math.max(.0001, u))) * tex.w / 16);
                int ty = (int) Math.floor((uv[1] + (uv[3] - uv[1]) * Math.min(.9999, Math.max(.0001, v))) * tex.h / 16);
                int c = tex.px[Math.max(0, Math.min(tex.h - 1, ty)) * tex.w + Math.max(0, Math.min(tex.w - 1, tx))];
                if (c >>> 24 < 26) continue;
                out.px[y * size + x] = over(shade(c, f.tint, light), out.px[y * size + x]);
                if (c >>> 24 > 200) depth[y * size + x] = z;
            }
        }
        return out;
    }
}
