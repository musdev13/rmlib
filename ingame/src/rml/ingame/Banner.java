package rml.ingame;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** A banner of a base colour and up to six layers, as a command, as an item and as a picture. */
final class Banner {
    static final int LAYERS = 6, WIDTH = 20, HEIGHT = 40;
    /** By the number the game has since 1.13; up to 1.12 it counts the other way. */
    static final String[] COLORS = {"white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"};
    static final int[] RGB = {0xF9FFFE, 0xF9801D, 0xC74EBD, 0x3AB3DA, 0xFED83D, 0x80C71F, 0xF38BAA, 0x474F52, 0x9D9D97, 0x169C9C, 0x8932B8, 0x3C44AA, 0x835432, 0x5E7C16, 0xB02E26, 0x1D1D21};
    /** The code of up to 1.20.4 and the name since 1.20.5. */
    static final String[][] PATTERNS = {{"bs", "stripe_bottom"}, {"ts", "stripe_top"}, {"ls", "stripe_left"}, {"rs", "stripe_right"}, {"cs", "stripe_center"}, {"ms", "stripe_middle"},
        {"drs", "stripe_downright"}, {"dls", "stripe_downleft"}, {"ss", "small_stripes"}, {"cr", "cross"}, {"sc", "straight_cross"}, {"ld", "diagonal_left"}, {"rud", "diagonal_up_right"},
        {"lud", "diagonal_up_left"}, {"rd", "diagonal_right"}, {"vh", "half_vertical"}, {"vhr", "half_vertical_right"}, {"hh", "half_horizontal"}, {"hhb", "half_horizontal_bottom"},
        {"bl", "square_bottom_left"}, {"br", "square_bottom_right"}, {"tl", "square_top_left"}, {"tr", "square_top_right"}, {"bt", "triangle_bottom"}, {"tt", "triangle_top"},
        {"bts", "triangles_bottom"}, {"tts", "triangles_top"}, {"mc", "circle"}, {"mr", "rhombus"}, {"bo", "border"}, {"cbo", "curly_border"}, {"bri", "bricks"}, {"gra", "gradient"},
        {"gru", "gradient_up"}, {"cre", "creeper"}, {"sku", "skull"}, {"flo", "flower"}, {"moj", "mojang"}};

    int base;
    /** {pattern index, colour} */
    final List<int[]> layers = new ArrayList<>();

    static Map<String, Object> map(Object... pairs) {
        Map<String, Object> m = new LinkedHashMap<>();
        for (int i = 0; i < pairs.length; i += 2) m.put((String) pairs[i], pairs[i + 1]);
        return m;
    }

    /** The item's data, for the versions that keep it in a tag (1.8 to 1.20.4). */
    Map<String, Object> item(int v) {
        boolean flat = v >= Commands.FLAT;
        Map<String, Object> m = ItemData.create(flat ? ItemData.Kind.MODERN : ItemData.Kind.MIDDLE, flat ? "minecraft:" + COLORS[base] + "_banner" : "minecraft:banner:" + (15 - base));
        if (layers.isEmpty()) return m;
        List<Object> l = new ArrayList<>();
        for (int[] q : layers) l.add(map("Pattern", PATTERNS[q[0]][0], "Color", new Snbt.Num(flat ? q[1] : 15 - q[1], 'i')));
        m.put("tag", map("BlockEntityTag", map("Patterns", l)));
        return m;
    }

    /** The /give without its slash. */
    String command(int v, String to) throws ItemData.Problem {
        if (v < Commands.COMPONENTS) return ItemData.command(v >= Commands.FLAT ? ItemData.Kind.MODERN : ItemData.Kind.MIDDLE, to, -1, item(v));
        StringBuilder b = new StringBuilder();
        for (int[] q : layers) b.append(b.length() > 0 ? "," : "").append("{pattern:\"minecraft:").append(PATTERNS[q[0]][1]).append("\",color:\"").append(COLORS[q[1]]).append("\"}");
        return "give " + to + " minecraft:" + COLORS[base] + "_banner" + (layers.isEmpty() ? "" : "[banner_patterns=[" + b + "]]") + " 1";
    }

    /** How much of the pattern's colour a point of the 20 x 40 cloth has, 0 to 1; close to the game's pictures, not the same. */
    static double cover(String code, int x, int y) {
        double u = (x + .5) / WIDTH, v = (y + .5) / HEIGHT, dx = x + .5 - 10, dy = y + .5 - 20;
        boolean on;
        switch (code) {
            case "bs": on = v > 2 / 3.0; break;
            case "ts": on = v < 1 / 3.0; break;
            case "ls": on = u < 1 / 3.0; break;
            case "rs": on = u > 2 / 3.0; break;
            case "cs": on = Math.abs(dx) < 3; break;
            case "ms": on = Math.abs(dy) < 3; break;
            case "drs": on = Math.abs(u - v) < .14; break;
            case "dls": on = Math.abs(1 - u - v) < .14; break;
            case "ss": on = x % 5 >= 1 && x % 5 <= 2; break;
            case "cr": on = Math.abs(u - v) < .1 || Math.abs(1 - u - v) < .1; break;
            case "sc": on = Math.abs(dx) < 2 || Math.abs(dy) < 2; break;
            case "ld": on = u + v < 1; break;
            case "rud": on = u + v > 1; break;
            case "lud": on = v > u; break;
            case "rd": on = u > v; break;
            case "vh": on = u < .5; break;
            case "vhr": on = u > .5; break;
            case "hh": on = v < .5; break;
            case "hhb": on = v > .5; break;
            case "bl": on = u < .5 && v > 2 / 3.0; break;
            case "br": on = u > .5 && v > 2 / 3.0; break;
            case "tl": on = u < .5 && v < 1 / 3.0; break;
            case "tr": on = u > .5 && v < 1 / 3.0; break;
            case "bt": on = 1 - v < .5 - Math.abs(u - .5); break;
            case "tt": on = v < .5 - Math.abs(u - .5); break;
            case "bts": on = y >= 36 - Math.abs(x % 6 - 3); break;
            case "tts": on = y < 4 + Math.abs(x % 6 - 3); break;
            case "mc": on = dx * dx + dy * dy < 36; break;
            case "mr": on = Math.abs(dx) / 7 + Math.abs(dy) / 11 < 1; break;
            case "bo": on = x < 2 || x > 17 || y < 2 || y > 37; break;
            case "cbo": on = x < 2 + (y / 2) % 2 || x > 17 - (y / 2) % 2 || y < 2 + (x / 2) % 2 || y > 37 - (x / 2) % 2; break;
            case "bri": on = y % 4 == 3 || (x + (y / 4 % 2) * 4) % 8 == 7; break;
            case "gra": return 1 - v;
            case "gru": return v;
            case "cre": on = y >= 14 && y < 18 && (x >= 4 && x < 8 || x >= 12 && x < 16) || x >= 8 && x < 12 && y >= 18 && y < 25 || y >= 21 && y < 29 && (x >= 6 && x < 8 || x >= 12 && x < 14); break;
            case "sku": on = dx * dx + (dy + 4) * (dy + 4) < 30 && !(Math.abs(Math.abs(dx) - 2.5) < 1.5 && Math.abs(dy + 4) < 1.5) || Math.abs(Math.abs(dx) - (dy - 3)) < 1.5 && dy > 2 && dy < 10; break;
            case "flo": on = dx * dx + dy * dy < 4 || Math.abs(Math.hypot(dx, dy) - 6) < 2 && (Math.abs(dx) < 2.5 || Math.abs(dy) < 2.5 || Math.abs(Math.abs(dx) - Math.abs(dy)) < 1.5); break;
            case "moj": on = dx * dx + dy * dy < 50 && !(dx * dx + (dy + 2) * (dy + 2) < 20) || Math.abs(dx) < 1 && dy < 7 && dy > -3; break;
            default: on = false;
        }
        return on ? 1 : 0;
    }
}
