package rml.ingame;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** The recipes section: search and results on the left, the recipe of the picked item on the right. */
final class RecipesView {
    private static final int ROW = 18, CELL = 18;

    final Recipes data = new Recipes();
    private final StringBuilder query = new StringBuilder();
    /** The search kept from last time is replaced by the first letter typed. */
    private boolean selected;
    /** The book and the item id, not the item: the book is read again when the language changes. */
    private Book book;
    private Book.Item item;
    private List<Book.Item> found = Collections.emptyList();
    private int page, scroll, usedScroll, columns = 1, rows = 1, usedRows = 1;
    private double split;
    private final ArrayDeque<String> back = new ArrayDeque<>(), forward = new ArrayDeque<>();

    /** Pictures by item; the least recently shown gives its cell away. */
    private final LinkedHashMap<String, Object[]> pictures = new LinkedHashMap<>(64, .75f, true);
    private int pictureSize;
    private static final Map<String, String[]> KINDS = new HashMap<>();

    static {
        String[][] k = {{"crafting", "Crafting", "Верстак"}, {"shapeless", "Crafting, any order", "Верстак, в любом порядке"}, {"smelting", "Furnace", "Печь"},
            {"blasting", "Blast furnace", "Плавильная печь"}, {"smoking", "Smoker", "Коптильня"}, {"campfire_cooking", "Campfire", "Костёр"},
            {"stonecutting", "Stonecutter", "Камнерез"}, {"smithing", "Smithing table", "Стол кузнеца"}};
        for (String[] r : k) KINDS.put(r[0], r);
    }

    static String tr(String en, String ru) { return Recipes.russian ? ru : en; }

    void open() {
        data.open();
        selected = query.length() > 0;
    }

    boolean hasBack() { return !back.isEmpty(); }
    boolean hasForward() { return !forward.isEmpty(); }
    boolean hasQuery() { return query.length() > 0; }

    String info() { return data.state != Recipes.State.READY ? null : book == null ? null : book.recipes.size() + tr(" recipes", " рецептов") + (book.noteEn == null ? "" : " · " + tr(book.noteEn, book.noteRu)); }

    // Input

    void type(int cp) {
        if (selected) query.setLength(0);
        if (query.length() < 60) query.appendCodePoint(cp);
        search();
    }

    void backspace() {
        if (selected) query.setLength(0);
        else if (query.length() > 0) query.setLength(query.offsetByCodePoints(query.length(), -1));
        search();
    }

    void clear() {
        query.setLength(0);
        search();
    }

    private void search() {
        scroll = 0;
        selected = false;
        if (book != null) found = book.search(query.toString());
        Hooks.debug("recipes search '" + query + "' " + found.size() + " found" + (found.isEmpty() ? "" : ", first " + found.get(0).id + " " + found.get(0).name));
    }

    void wheel(int notches, double x) {
        if (x < split) scroll -= notches * 2;
        else usedScroll -= notches;
    }

    private String place() { return item == null ? "" : item.id + "\n" + page; }

    private void go(ArrayDeque<String> from, ArrayDeque<String> to) {
        if (from.isEmpty()) return;
        to.push(place());
        String[] p = from.pop().split("\n");
        item = p[0].isEmpty() ? null : book.items.get(p[0]);
        page = p.length > 1 ? Integer.parseInt(p[1]) : 0;
        usedScroll = 0;
        report();
    }

    void back() { go(back, forward); }
    void forward() { go(forward, back); }

    private void pick(Book.Item i) {
        if (i == item) return;
        if (item != null) back.push(place());
        while (back.size() > 100) back.removeLast();
        forward.clear();
        item = i;
        page = 0;
        usedScroll = 0;
        report();
    }

    private void turn(int by) {
        page = Math.floorMod(page + by, item.made.size());
        report();
    }

    /** Lets a test compare what is shown without reading pixels. */
    private void report() {
        if (!Hooks.debug || item == null) return;
        StringBuilder b = new StringBuilder("recipes show ").append(item.id).append(" '").append(item.name).append("' ").append(page + 1).append('/').append(item.made.size());
        if (!item.made.isEmpty()) {
            Book.Recipe r = item.made.get(page);
            b.append(' ').append(r.kind).append(' ').append(r.w).append('x').append(r.h).append(" x").append(r.count).append(" [");
            for (int i = 0; i < r.cells.length; i++) {
                Book.Item[] c = r.cells[i];
                b.append(i == 0 ? "" : i % r.w == 0 ? " / " : ", ").append(c == null ? "-" : c[0].name + (c.length > 1 ? "+" + (c.length - 1) : ""));
            }
            b.append(']');
        }
        Hooks.debug(b.append(" used in ").append(item.usedIn.size()).toString());
    }

    // Drawing

    /** Why there are no items yet. */
    String state() {
        if (data.state == Recipes.State.FAILED) return tr("Recipes could not be read in this version", "Не удалось прочитать рецепты в этой версии");
        if (data.state == Recipes.State.EMPTY) return tr("The game has not loaded its recipes yet: enter a world first", "Игра ещё не загрузила рецепты: сначала войдите в мир");
        return tr("Reading recipes...", "Читаю рецепты...");
    }

    /** Takes over what the worker has ready; both sections with items need it in every frame. */
    void refresh(Ui g) {
        data.pump();
        if (book != data.book) {
            book = data.book;
            item = item == null ? null : book.items.get(item.id);
            pictures.clear();
            boolean keep = selected;
            search();
            selected = keep;
        }
        int size = 16 * Math.min(g.scale, 4);
        if (size != pictureSize) {
            pictureSize = size;
            pictures.clear();
        }
    }

    void draw(Ui g, int x, int y, int w, int h) {
        if (book == null) {
            String t = state();
            g.text(t, x + (w - g.wide(t, g.small)) / 2, y + h / 2 - 4, 0xD8D8D8, g.small);
            return;
        }
        int lw = w >= 300 ? w - 190 : w / 2;
        split = x + lw + 3;
        list(g, x, y, lw, h);
        recipe(g, x + lw + 6, y, w - lw - 6, h);
    }

    private void list(Ui g, int x, int y, int w, int h) {
        // The game's own text field.
        g.rect(x, y, w, 14, 0xA0A0A0);
        g.rect(x + 1, y + 1, w - 2, 12, 0);
        g.clip(x + 2, y + 1, w - 4, 12);
        boolean blink = System.currentTimeMillis() / 400 % 2 == 0;
        String q = query.toString();
        if (q.isEmpty()) g.text(tr("Search by name or id", "Поиск по названию или id"), x + 6, y + 4, 0x707070, g.small);
        double shift = Math.max(0, g.wide(q, g.scale) + 10 - (w - 4));
        if (selected) g.rect(x + 3 - shift, y + 2, g.wide(q, g.scale) + 1, 10, 0x2B4F77);
        double end = x + 4 - shift + g.text(q, x + 4 - shift, y + 3, 0xE0E0E0, g.scale);
        if (blink) g.rect(end, y + 2, 1, 10, 0xD0D0D0);
        g.unclip();

        int top = y + 17, ph = h - 17;
        pane(g, x, top, w, ph);
        columns = w >= 180 ? 2 : 1;
        rows = Math.max(1, (ph - 2) / ROW);
        int total = (found.size() + columns - 1) / columns;
        scroll = Math.max(0, Math.min(scroll, total - rows));
        double cw = (w - 2 - (total > rows ? 4 : 0)) / (double) columns;
        g.clip(x + 1, top + 1, w - 2, ph - 2);
        for (int i = scroll * columns; i < found.size() && i < (scroll + rows) * columns; i++) {
            final Book.Item it = found.get(i);
            double cx = x + 1 + i % columns * cw, cy = top + 1 + (i / columns - scroll) * ROW;
            boolean over = g.over(cx, cy, cw, ROW);
            if (it == item) g.rect(cx, cy, cw, ROW, 0x264A66);
            else if (over) g.rect(cx, cy, cw, ROW, 0x292929);
            picture(g, it, cx + 1, cy + 1);
            g.text(fit(g, name(g, it), cw - 22), cx + 19, cy + 6, 0xD8D8D8, g.small);
            g.zone(cx, cy, cw, ROW, () -> pick(it), tip(g, it));
        }
        g.unclip();
        if (found.isEmpty()) {
            String t = tr("Nothing found", "Ничего не найдено");
            g.text(t, x + (w - g.wide(t, g.small)) / 2, top + ph / 2 - 3, 0x8C8C8C, g.small);
        }
        if (total > rows) {
            double track = ph - 2, th = Math.max(12, track * rows / total);
            g.rect(x + w - 4, top + 1 + (track - th) * scroll / (total - rows), 3, th, 0x5E5E5E);
        }
    }

    static void pane(Ui g, double x, double y, double w, double h) {
        g.rect(x, y, w, h, 0x373737);
        g.rect(x + 1, y + 1, w - 1, h - 1, 0x4A4A4A);
        g.rect(x + 1, y + 1, w - 2, h - 2, 0x1B1B1B);
    }

    private void recipe(Ui g, int x, int y, int w, int h) {
        g.panel(x, y, w, h);
        if (item == null) {
            String t = tr("Pick an item on the left", "Выберите предмет слева");
            g.text(t, x + (w - g.wide(t, g.small)) / 2, y + h / 2 - 4, 0x606060, g.small);
            return;
        }
        picture(g, item, x + 6, y + 5);
        g.text(fit(g, name(g, item), w - 34), x + 26, y + 6, 0x404040, g.small);
        g.text(fit(g, item.id, w - 34), x + 26, y + 14, 0x808080, g.small);

        int gy = y + 38, below = gy + 60;
        if (item.made.isEmpty()) {
            String t = tr("No recipe for this item", "Для этого предмета нет рецепта");
            g.text(t, x + (w - g.wide(t, g.small)) / 2, y + 30, 0x606060, g.small);
            below = y + 44;
        } else {
            Book.Recipe r = item.made.get(page);
            String[] kind = KINDS.get(r.kind);
            // The name of the kind stops where the pager begins.
            double room = w - 16;
            if (item.made.size() > 1) {
                String n = page + 1 + "/" + item.made.size();
                double nw = Math.max(24, g.wide(n, g.small) + 4), px = x + w - 8 - 12 - nw - 12;
                room = px - x - 11;
                arrow(g, px, y + 24, "<", -1);
                g.text(n, px + 12 + (nw - g.wide(n, g.small)) / 2, y + 27, 0x404040, g.small);
                arrow(g, px + 12 + nw, y + 24, ">", 1);
            }
            g.text(fit(g, r.added ? tr("Added recipe", "Добавленный рецепт") : kind == null ? r.kind : tr(kind[1], kind[2]), room), x + 8, y + 27, r.added ? 0x9A4A00 : 0x404040, g.small);
            boolean grid = r.kind.equals("crafting") || r.kind.equals("shapeless");
            int cw = grid ? 3 : r.w, ch = grid ? 3 : r.h, left = x + (w - cw * CELL - 58) / 2, cy = gy + (3 - ch) * CELL / 2;
            for (int i = 0; i < cw * ch; i++) slot(g, left + i % cw * CELL, cy + i / cw * CELL, i % cw < r.w && i / cw < r.h ? r.cells[i / cw * r.w + i % cw] : null,
                    i % cw < r.w && i / cw < r.h ? r.tags[i / cw * r.w + i % cw] : null);
            int ax = left + cw * CELL + 6, ay = gy + 27;
            g.rect(ax, ay - 1.5, 13, 3, 0x8B8B8B);
            for (int i = 0; i < 7; i++) g.rect(ax + 13 + i, ay - 7 + i, 1, 14 - 2 * i, 0x8B8B8B);
            int rx = ax + 26;
            bevel(g, rx, ay - 13, 26);
            picture(g, item, rx + 5, ay - 8);
            if (r.count > 1) {
                String n = "" + r.count;
                double nx = rx + 22 - g.wide(n, g.scale);
                g.text(n, nx + 1, ay + 2, 0x3F3F3F, g.scale);
                g.text(n, nx, ay + 1, 0xFFFFFF, g.scale);
            }
            g.zone(rx, ay - 13, 26, 26, null, tip(g, item));
        }

        List<Book.Item> used = new ArrayList<>(item.usedIn);
        if (used.isEmpty()) return;
        g.text(tr("Used in ", "Используется в ") + "(" + used.size() + ")", x + 8, below + 2, 0x404040, g.small);
        int uy = below + 11, per = (w - 14) / CELL;
        usedRows = Math.max(1, (y + h - 6 - uy) / CELL);
        int total = (used.size() + per - 1) / per;
        usedScroll = Math.max(0, Math.min(usedScroll, total - usedRows));
        for (int i = usedScroll * per; i < used.size() && i < (usedScroll + usedRows) * per; i++) {
            slot(g, x + 7 + i % per * CELL, uy + (i / per - usedScroll) * CELL, new Book.Item[] {used.get(i)}, null);
        }
        if (total > usedRows) {
            double track = usedRows * CELL, th = Math.max(8, track * usedRows / total);
            g.rect(x + 8 + per * CELL, uy + (track - th) * usedScroll / (total - usedRows), 2, th, 0x8B8B8B);
        }
    }

    private void arrow(Ui g, double x, double y, String s, int by) {
        boolean over = g.over(x, y, 12, 12);
        g.rect(x, y, 12, 12, 0);
        g.rect(x + 1, y + 1, 10, 10, over ? 0x7F88BF : 0x6F6F6F);
        g.text(s, x + 4, y + 2, 0xFFFFFF, g.scale);
        g.zone(x, y, 12, 12, () -> turn(by), new String[][] {{by < 0 ? tr("Previous recipe", "Предыдущий рецепт") : tr("Next recipe", "Следующий рецепт"), "FFFFFF"}});
    }

    private static void bevel(Ui g, double x, double y, int size) {
        g.rect(x, y, size, size, 0x373737);
        g.rect(x + 1, y + 1, size - 1, size - 1, 0xFFFFFF);
        g.rect(x + 1, y + 1, size - 2, size - 2, 0x8B8B8B);
    }

    /** A slot whose options take turns, one a second. */
    private void slot(Ui g, double x, double y, Book.Item[] options, String tag) {
        bevel(g, x, y, CELL);
        if (options == null) return;
        final Book.Item it = options[(int) (System.currentTimeMillis() / 1000 % options.length)];
        picture(g, it, x + 1, y + 1);
        if (g.over(x, y, CELL, CELL)) g.rect(x + 1, y + 1, 16, 16, 0xFFFFFF, 80);
        List<String[]> tip = new ArrayList<>(java.util.Arrays.asList(tip(g, it)));
        if (options.length > 1) {
            tip.add(new String[] {tr("Any of ", "Любой из ") + options.length + (tag == null ? ":" : ", " + tag + ":"), "FFFF55"});
            for (int i = 0; i < options.length && i < 8; i++) tip.add(new String[] {" " + name(g, options[i]), options[i] == it ? "FFFFFF" : "AAAAAA"});
            if (options.length > 8) tip.add(new String[] {" ... +" + (options.length - 8), "AAAAAA"});
        }
        g.zone(x, y, CELL, CELL, () -> pick(it), tip.toArray(new String[0][]));
    }

    /** The name in the game's language, or in English when our font lacks its letters. */
    static String name(Ui g, Book.Item i) { return g.art.can(i.name) ? i.name : i.english; }

    static String[][] tip(Ui g, Book.Item i) {
        String n = name(g, i);
        if (n.equals(i.english)) return new String[][] {{n, "FFFFFF"}, {i.id, "555555"}};
        return new String[][] {{n, "FFFFFF"}, {i.english, "AAAAAA"}, {i.id, "555555"}};
    }

    static String fit(Ui g, String s, double w) {
        if (g.wide(s, g.small) <= w) return s;
        while (s.length() > 1 && g.wide(s + "...", g.small) > w) s = s.substring(0, s.length() - 1);
        return s.trim() + "...";
    }

    void picture(Ui g, final Book.Item it, double x, double y) {
        Object[] p = pictures.get(it.id);
        if (p == null) {
            final int cell;
            if (pictures.size() < Art.CELL_COUNT) {
                cell = pictures.size();
            } else {
                String oldest = pictures.keySet().iterator().next();
                cell = (Integer) pictures.remove(oldest)[1];
            }
            // sprite, cell, whether it was looked for
            final Object[] mine = {null, cell, null};
            pictures.put(it.id, mine);
            final Art art = g.art;
            data.picture(it, pictureSize, png -> {
                mine[2] = true;
                if (pictures.get(it.id) == mine && png != null) mine[0] = art.cell(cell, png);
            });
            return;
        }
        if (p[0] != null) {
            g.item((Art.Sprite) p[0], x, y);
        } else if (p[2] != null) {
            g.rect(x + 1, y + 1, 14, 14, 0x3A3A3A);
            g.text("?", x + 5.5, y + 4.5, 0xA0A0A0, g.scale);
        }
    }
}
