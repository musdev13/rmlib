package rml.ingame;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.HashMap;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * One texture with everything the menu draws. Pictures and letters come from the running game's own jar, whose paths
 * changed several times; whatever a version does not have is replaced by a simple picture of ours (res/*.txt).
 */
final class Art {
    static final class Sprite {
        int x, y, w, h;
        /** Letters only: pen advance and vertical offset, in font pixels. */
        int advance, dy;
    }

    static final int SIZE = 1024;
    /** The lower part holds item pictures, drawn when they are first seen. */
    private static final int CELLS = 384, CELL = 64;
    static final int CELL_COUNT = SIZE / CELL * ((SIZE - CELLS) / CELL) - 1;
    /** The last cell is the picture of the file looked at. */
    static final int PREVIEW = CELL_COUNT;
    private static final String TEX = "assets/minecraft/textures/";
    private final int[] atlas = new int[SIZE * SIZE];
    private final Map<String, Sprite> sprites = new HashMap<>();
    private final Map<Character, Sprite> letters = new HashMap<>();
    /** Cells changed since the last upload. */
    final java.util.LinkedHashSet<Integer> dirty = new java.util.LinkedHashSet<>();
    private int penX = 4, penY, rowH = 4;

    Art() throws IOException {
        for (int y = 0; y < 3; y++) for (int x = 0; x < 3; x++) atlas[y * SIZE + x] = -1;
        latin();
        gameLetters("assets/minecraft/font/include/default.json");
        gameLetters("assets/minecraft/font/default.json");
        ownLetters();

        Map<String, Png> own = ownIcons();
        dirt();
        Png tabs = png(TEX + "gui/container/creative_inventory/tabs.png", "gui/allitems.png");
        String tab = TEX + "gui/sprites/container/creative_inventory/tab_top_";
        tab("tab_on", png(tab + "selected_2.png"), tabs, 32);
        tab("tab_off", png(tab + "unselected_2.png"), tabs, 0);

        Png beacon = png(TEX + "gui/container/beacon.png", "gui/beacon.png");
        if (beacon != null && beacon.w != 256) beacon = null;
        String b = TEX + "gui/sprites/container/beacon/";
        String[] names = {"button", "button_highlighted", "button_disabled"};
        int[] at = {0, 66, 44}, fill = {0xFF8B8B8B, 0xFF7F88BF, 0xFF4B4B4B};
        for (int i = 0; i < 3; i++) {
            Png p = png(b + names[i] + ".png");
            add(names[i], p != null ? p : beacon != null ? beacon.crop(at[i], 219, 22, 22) : box(fill[i]));
        }

        Png arrows = png(TEX + "gui/recipe_book.png");
        if (arrows != null && arrows.w != 256) arrows = null;
        String s = TEX + "gui/sprites/";
        icon("copy", own, png(s + "icon/news.png"));
        icon("search", own, png(s + "icon/search.png"));
        icon("back", own, png(s + "recipe_book/page_backward.png"), arrows == null ? null : arrows.crop(14, 208, 12, 17));
        icon("forward", own, png(s + "recipe_book/page_forward.png"), arrows == null ? null : arrows.crop(1, 208, 12, 17));
        icon("cancel", own, png(b + "cancel.png"), beacon == null ? null : beacon.crop(112, 220, 18, 18));
        icon("apply", own, png(b + "confirm.png"), beacon == null ? null : beacon.crop(90, 220, 18, 18));

        for (String n : new String[] {"undo", "redo", "reload", "warning", "edit", "path", "duplicate", "newfolder", "open", "delete", "rename"}) icon(n, own);

        Png items = png("gui/items.png");
        if (items != null && items.w != 256) items = null;
        Png table = png(TEX + "block/crafting_table_top.png", TEX + "blocks/crafting_table_top.png", "textures/blocks/workbench_top.png");
        Png terrain = table == null ? png("terrain.png") : null;
        if (terrain != null && terrain.w == 256) table = terrain.crop(11 * 16, 2 * 16, 16, 16);
        add("recipes", table != null && table.w == 16 ? table : own.get("copy"));
        item("inventory", own.get("folder"), items, 2, 1, "iron_chestplate", "chestplate_iron", "chestplateIron");
        item("tag", own.get("tag"), items, 10, 2, "name_tag", "sign");
        item("config", own.get("paper"), items, 10, 3, "writable_book", "book_writable", "writingBook");
        item("files", own.get("folder"), items, 7, 9, "bundle", "chest_minecart", "minecart_chest", "minecartChest");
        item("commands", own.get("edit"), items, 14, 2, "writable_book", "paper");
        item("brewing", own.get("paper"), items, 12, 10, "brewing_stand");
        item("kits", own.get("folder"), items, 3, 1, "chest_minecart", "minecart_chest", "diamond_chestplate", "chestplate_diamond", "diamondChestplate");
        item("world", own.get("reload"), items, 6, 4, "clock_00", "clock");
        item("points", own.get("path"), items, 12, 3, "filled_map", "map_filled", "map");
    }

    Sprite get(String name) { return sprites.get(name); }

    Sprite letter(char c) { return letters.get(c); }

    /** Advance in font pixels, as in the game: 4 for a space, 6 for an unknown letter. */
    int advance(char c) {
        Sprite s = letters.get(c);
        return s != null ? s.advance : c == ' ' ? 4 : 6;
    }

    int width(CharSequence s) {
        int w = 0;
        for (int i = 0; i < s.length(); i++) w += advance(s.charAt(i));
        return w;
    }

    ByteBuffer rgba() {
        dirty.clear();
        return rgba(new int[] {0, 0, SIZE, SIZE});
    }

    ByteBuffer rgba(int[] area) {
        ByteBuffer b = ByteBuffer.allocateDirect(area[2] * area[3] * 4).order(ByteOrder.BIG_ENDIAN);
        for (int y = 0; y < area[3]; y++) for (int x = 0; x < area[2]; x++) {
            int c = atlas[(area[1] + y) * SIZE + area[0] + x];
            b.putInt(c << 8 | c >>> 24);
        }
        b.flip();
        return b;
    }

    private Sprite place(Png p) {
        if (penX + p.w > SIZE) {
            penX = 0;
            penY += rowH;
            rowH = 0;
        }
        if (penY + p.h > CELLS) throw new IllegalStateException("atlas full");
        Sprite s = new Sprite();
        s.x = penX;
        s.y = penY;
        s.w = p.w;
        s.h = p.h;
        for (int y = 0; y < p.h; y++) System.arraycopy(p.px, y * p.w, atlas, (penY + y) * SIZE + penX, p.w);
        penX += p.w + 1;
        rowH = Math.max(rowH, p.h + 1);
        return s;
    }

    /** Puts an item picture of up to 64 x 64 into a cell. */
    Sprite cell(int n, Png p) {
        Sprite s = new Sprite();
        s.x = n % (SIZE / CELL) * CELL;
        s.y = CELLS + n / (SIZE / CELL) * CELL;
        s.w = p.w;
        s.h = p.h;
        for (int y = 0; y < p.h; y++) System.arraycopy(p.px, y * p.w, atlas, (s.y + y) * SIZE + s.x, p.w);
        dirty.add(n);
        return s;
    }

    /** x, y, width and height of a cell, for its upload. */
    static int[] area(int n) { return new int[] {n % (SIZE / CELL) * CELL, CELLS + n / (SIZE / CELL) * CELL, CELL, CELL}; }

    /** Whether every letter can be drawn. */
    boolean can(String s) {
        for (int i = 0; i < s.length(); i++) if (s.charAt(i) != ' ' && !letters.containsKey(s.charAt(i))) return false;
        return true;
    }

    private void add(String name, Png p) { sprites.put(name, place(p)); }

    // Files of the running game

    static boolean exists(String path) {
        for (ClassLoader l : new ClassLoader[] {Live.loader(), Hooks.lwjgl, ClassLoader.getSystemClassLoader()}) if (l != null && l.getResource(path) != null) return true;
        return false;
    }

    /** The text of one of the game's files, or null. */
    static String text(String path) throws IOException {
        InputStream in = open(path);
        return in == null ? null : read(in);
    }

    static InputStream open(String path) {
        for (ClassLoader l : new ClassLoader[] {Live.loader(), Hooks.lwjgl, Thread.currentThread().getContextClassLoader(), ClassLoader.getSystemClassLoader()}) {
            InputStream in = l == null ? null : l.getResourceAsStream(path);
            if (in != null) return in;
        }
        return null;
    }

    /** The first of the paths that exists and can be read, or null. */
    static Png png(String... paths) {
        for (String p : paths) {
            InputStream in = open(p);
            if (in == null) continue;
            try {
                return Png.read(in);
            } catch (IOException | RuntimeException e) {
                Hooks.debug("cannot read " + p + ": " + e);
            }
        }
        return null;
    }

    // Letters

    private void letter(char c, Png cell, int dy) {
        int last = -1;
        for (int i = 0; i < cell.px.length; i++) {
            if (cell.px[i] >>> 24 > 20) last = Math.max(last, i % cell.w);
            // Colour comes from the vertices.
            cell.px[i] = cell.px[i] >>> 24 > 20 ? -1 : 0;
        }
        if (last < 0) return;
        Sprite s = place(cell);
        s.advance = last + 2;
        s.dy = dy;
        letters.put(c, s);
    }

    private void latin() throws IOException {
        Png p = png(TEX + "font/ascii.png", "font/default.png", "default.png");
        if (p == null || p.w != 128 || p.h != 128) throw new IOException("the game's font was not found");
        for (char c = 33; c < 127; c++) letter(c, p.crop((c & 15) * 8, (c >> 4) * 8, 8, 8), 0);
        // The second half of the sheet follows the old DOS order.
        String more = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»";
        for (int i = 0; i < more.length(); i++) letter(more.charAt(i), p.crop((i & 15) * 8, 64 + (i >> 4) * 8, 8, 8), 0);
    }

    private static boolean wanted(char c) { return c >= 0x400 && c < 0x460 || c >= 0xA1 && c < 0x250 || c >= 0x370 && c < 0x400 || "ҐґІі«»—–…№".indexOf(c) >= 0; }

    /** Since 1.13 the font is described by JSON; only its bitmap parts are read. */
    private void gameLetters(String path) throws IOException {
        InputStream in = open(path);
        if (in == null) return;
        String json = read(in);
        Matcher m = Pattern.compile("\"file\"\\s*:\\s*\"minecraft:(font/[a-z_]+\\.png)\"([^\\[]*)\"chars\"\\s*:\\s*\\[(.*?)\"\\s*]", Pattern.DOTALL).matcher(json);
        while (m.find()) {
            Png sheet = png(TEX + m.group(1));
            if (sheet == null) continue;
            Matcher a = Pattern.compile("\"ascent\"\\s*:\\s*(\\d+)").matcher(m.group(2));
            int ascent = a.find() ? Integer.parseInt(a.group(1)) : 7;
            Matcher row = Pattern.compile("\"((?:\\\\.|[^\"\\\\])*)\"").matcher(m.group(3) + '"');
            java.util.List<String> rows = new java.util.ArrayList<>();
            while (row.find()) rows.add(unescape(row.group(1)));
            if (rows.isEmpty()) continue;
            int h = sheet.h / rows.size();
            for (int y = 0; y < rows.size(); y++) {
                String r = rows.get(y);
                int w = sheet.w / Math.max(1, r.length());
                for (int x = 0; x < r.length(); x++) {
                    char c = r.charAt(x);
                    if (wanted(c) && !letters.containsKey(c)) letter(c, sheet.crop(x * w, y * h, w, h), 7 - ascent);
                }
            }
        }
    }

    private static String unescape(String s) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '\\' && s.charAt(i + 1) == 'u') {
                c = (char) Integer.parseInt(s.substring(i + 2, i + 6), 16);
                i += 5;
            } else if (c == '\\') {
                c = s.charAt(++i);
            }
            b.append(c);
        }
        return b.toString();
    }

    /** Our Cyrillic for versions whose bitmap font has none; letters that look Latin reuse the game's. */
    private void ownLetters() throws IOException {
        String cyr = "АВЕКМНОРСТХІаеорсухі", lat = "ABEKMHOPCTXIaeopcyxi";
        for (int i = 0; i < cyr.length(); i++) {
            Sprite s = letters.get(lat.charAt(i));
            if (s != null && !letters.containsKey(cyr.charAt(i))) letters.put(cyr.charAt(i), s);
        }
        for (String line : read(own("glyphs.txt")).split("\n")) {
            String[] f = line.split(" ");
            if (f.length < 3 || letters.containsKey(f[0].charAt(0))) continue;
            letter(f[0].charAt(0), art(f[2]), Integer.parseInt(f[1]));
        }
    }

    // Pictures

    static String ownText(String name) throws IOException {
        InputStream in = own(name);
        return in == null ? null : read(in);
    }

    private static InputStream own(String name) { return ClassLoader.getSystemResourceAsStream("rml/ingame/" + name); }

    static String read(InputStream in) throws IOException {
        try (InputStream i = in) {
            ByteArrayOutputStream b = new ByteArrayOutputStream();
            byte[] buf = new byte[8192];
            for (int n; (n = i.read(buf)) > 0; ) b.write(buf, 0, n);
            return b.toString("UTF-8");
        }
    }

    private static Png art(String s) {
        String[] rows = s.trim().split("/");
        Png p = new Png(rows[0].length(), rows.length);
        String keys = "#kwgbroly";
        int[] colors = {-1, 0xFF202020, 0xFFF4F4F4, 0xFFA8A8A8, 0xFF9CCBE8, 0xFFD83A3A, 0xFF9A6A3A, 0xFF62C94A, 0xFFE8C35A};
        for (int y = 0; y < p.h; y++) for (int x = 0; x < Math.min(p.w, rows[y].length()); x++) {
            int k = keys.indexOf(rows[y].charAt(x));
            if (k >= 0) p.px[y * p.w + x] = colors[k];
        }
        return p;
    }

    private static Map<String, Png> ownIcons() throws IOException {
        Map<String, Png> m = new HashMap<>();
        for (String line : read(own("icons.txt")).split("\n")) {
            int i = line.indexOf(' ');
            if (i > 0) m.put(line.substring(0, i), art(line.substring(i + 1)));
        }
        return m;
    }

    private void icon(String name, Map<String, Png> own, Png... game) {
        Png p = own.get(name);
        for (int i = game.length - 1; i >= 0; i--) if (game[i] != null) p = game[i];
        p = p.trim();
        add(name, p);
        add(name + "_off", p.gray());
    }

    private void item(String name, Png own, Png sheet, int col, int row, String... files) {
        Png p = null;
        for (String f : files) if (p == null) p = png(TEX + "item/" + f + ".png", TEX + "items/" + f + ".png", "textures/items/" + f + ".png");
        if (p == null && sheet != null) p = sheet.crop(col * 16, row * 16, 16, 16);
        // An item added later has an empty cell in the sheet.
        if (p != null && p.blank()) p = null;
        if (p == null || p.w != 16) p = own;
        // Animated pictures keep their frames below each other.
        add(name, p.h > p.w ? p.crop(0, 0, p.w, p.w) : p);
    }

    private void dirt() {
        Png p = png(TEX + "block/dirt.png", TEX + "blocks/dirt.png", "textures/blocks/dirt.png");
        Png terrain = p == null ? png("terrain.png") : null;
        if (terrain != null && terrain.w == 256) p = terrain.crop(32, 0, 16, 16);
        if (p == null || p.w != 16) {
            p = new Png(16, 16);
            int[] c = {0xFF866043, 0xFF79553A, 0xFF593D29, 0xFF966C4A};
            java.util.Random r = new java.util.Random(7);
            for (int i = 0; i < 256; i++) p.px[i] = c[r.nextInt(4)];
        }
        add("dirt", p);
    }

    /** Before 1.20.2 the tabs were 28 wide in one sheet; the middle columns are dropped to get today's 26. */
    private void tab(String name, Png now, Png sheet, int y) {
        Png p = now;
        if (p == null && sheet != null && sheet.w == 256) {
            Png a = sheet.crop(28, y, 13, 32), b = sheet.crop(43, y, 13, 32);
            p = new Png(26, 32);
            for (int i = 0; i < p.px.length; i++) p.px[i] = i % 26 < 13 ? a.px[i / 26 * 13 + i % 26] : b.px[i / 26 * 13 + i % 26 - 13];
        }
        if (p == null || p.w != 26 || p.h != 32) {
            boolean on = name.equals("tab_on");
            p = new Png(26, 32);
            for (int i = 0; i < p.px.length; i++) {
                int x = i % 26, r = i / 26;
                p.px[i] = r == 0 || x == 0 || x == 25 ? 0xFF000000 : r < 3 || x < 3 ? -1 : x > 22 ? 0xFF555555 : on ? 0xFFC6C6C6 : 0xFF8B8B8B;
            }
        }
        add(name, p);
    }

    private static Png box(int fill) {
        Png p = new Png(22, 22);
        for (int i = 0; i < p.px.length; i++) {
            int x = i % 22, y = i / 22;
            p.px[i] = x == 0 || y == 0 || x == 21 || y == 21 ? 0xFF000000 : x == 1 || y == 1 ? 0xFFDDDDDD : x == 20 || y == 20 ? 0xFF3F3F3F : fill;
        }
        return p;
    }
}
