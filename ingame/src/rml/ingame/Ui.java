package rml.ingame;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

/** The menu in the look of the game's containers: a panel with creative tabs, a sunken dirt field and a button strip. */
final class Ui extends Canvas {
    private static final int W = 384, H = 228, EDGE = 8, STRIP = 32, TAB = 28;
    /** Picture, English and Russian title. */
    static final String[][] SECTIONS = {{"recipes", "Recipes", "Рецепты"}, {"inventory", "Inventory", "Инвентарь"}, {"tag", "Item", "Предмет"}, {"config", "Plugin settings", "Настройки плагинов"}, {"files", "Files", "Файлы"}, {"commands", "Commands", "Команды"}, {"brewing", "Brewing", "Зельеварение"}, {"kits", "Kits", "Наборы"}, {"world", "World", "Мир"}, {"points", "Points", "Точки"}};

    private static final class Zone {
        double x, y, w, h;
        Runnable click;
        String[][] tip;
    }

    private List<Zone> zones = new ArrayList<>();
    private final RecipesView recipes = new RecipesView();
    private final ItemView item = new ItemView(this, recipes);
    private final InventoryView inventory = new InventoryView(this, recipes, item);
    static final int CONFIG = 3, FILES = 4;
    private final ConfigView config = new ConfigView(this);
    private final FilesView files = new FilesView(this, config);
    private static final int COMMANDS = 5;
    /** The sections after the files, by their number. */
    private final Page[] pages = {new CommandsView(this, item, recipes), new BrewingView(this, item, recipes), new KitsView(this, item, recipes), new WorldView(this, item, recipes), new PointsView(this, item, recipes)};
    private int tabPage;
    /** Whether Shift and Alt are held, as of the last press. */
    boolean shift, alt;
    private Drag drag;
    private String toast;
    private long toastUntil, mayCloseUntil;

    /** Follows the pointer from a press until the button is released. */
    interface Drag { void point(double x, double y, boolean moving); }

    void press(Drag d) {
        drag = d;
        d.point(mx, my, false);
    }
    private int section;
    /** The text field that gets the keys in the item section. */
    Editor focus;
    private Editor dragged;
    private double mx = -1, my = -1;
    /** Set by the Cancel button; the input side closes the menu. */
    boolean close;

    void mouse(double x, double y) {
        mx = x / scale;
        my = y / scale;
    }

    /** While this runs the menu is not drawn, so that the world is seen. */
    private long hiddenUntil, nextBurst;
    private Runnable meanwhile;

    void hide(long ms, Runnable burst) {
        hiddenUntil = System.currentTimeMillis() + ms;
        nextBurst = 0;
        meanwhile = burst;
    }

    void click() {
        if (System.currentTimeMillis() < hiddenUntil) {
            hiddenUntil = 0;
            return;
        }
        for (int i = zones.size() - 1; i >= 0; i--) {
            Zone z = zones.get(i);
            if (!over(z.x, z.y, z.w, z.h)) continue;
            if (z.click != null) z.click.run();
            break;
        }
        Hooks.debug("ui click " + (int) mx + "," + (int) my + " section=" + section);
    }

    /** A field was clicked: it gets the keys, and the pointer selects in it until the button is released. */
    void focus(Editor e) {
        focus = dragged = e;
        e.point(this, mx, my, false);
    }

    void released() {
        dragged = null;
        drag = null;
    }

    /** Esc. @return false if there is nothing to leave and the menu is to close */
    boolean escape() {
        if (System.currentTimeMillis() < hiddenUntil) {
            hiddenUntil = 0;
            return true;
        }
        if (section == CONFIG) {
            config.cancel();
            return true;
        }
        return section == FILES && files.escape();
    }

    private Page page() { return section > FILES ? pages[section - FILES - 1] : null; }

    private boolean available(int i) {
        if (i <= FILES) return true;
        return i == section || pages[i - FILES - 1].available();
    }

    private List<Integer> visible() {
        List<Integer> l = new ArrayList<>();
        for (int i = 0; i < SECTIONS.length; i++) if (available(i)) l.add(i);
        return l;
    }

    /** Ctrl+number: the n-th tab shown, from 0. */
    void shortcut(int n) {
        List<Integer> l = visible();
        if (n < l.size()) select(l.get(n));
    }

    /** Asked before closing: with changes not saved, the first time says so and keeps the menu open. */
    boolean mayClose() {
        java.util.List<String> unsaved = config.unsaved();
        long now = System.currentTimeMillis();
        if (unsaved.isEmpty() || now < mayCloseUntil) {
            mayCloseUntil = 0;
            return true;
        }
        mayCloseUntil = now + 5000;
        toastUntil = now + 5000;
        toast = RecipesView.tr("Not saved: ", "Не сохранено: ") + String.join(", ", unsaved) + RecipesView.tr(". Close again to leave it for later", ". Закройте ещё раз, чтобы оставить на потом");
        Hooks.debug("ui " + toast);
        return false;
    }

    /** @param notches positive is away from the user */
    void wheel(int notches) {
        if (section == 0) recipes.wheel(notches, mx);
        else if (section == 2) item.wheel(notches, mx);
        else if (section == CONFIG) config.wheel(notches);
        else if (section == FILES) files.wheel(notches, mx);
        else if (page() != null) page().wheel(notches);
    }

    void opened() {
        dragged = null;
        drag = null;
        toast = null;
        hiddenUntil = 0;
        if (section == FILES) files.open();
        item.target(-1);
        inventory.open();
        item.open();
        recipes.open();
        for (Page p : pages) p.open();
    }

    void select(int i) {
        if (i == section) return;
        section = i;
        focus = dragged = null;
        drag = null;
        inventory.open();
        if (i == FILES) files.open();
        if (i == 2) item.target(-1);
        if (page() != null) page().open();
        // The page of tabs that has the chosen one.
        tabPage = -1;
    }

    /** Opens the item section on a slot of the inventory. */
    void edit(int slot) {
        select(2);
        item.target(slot);
    }

    private static String title(int i) { return RecipesView.tr(SECTIONS[i][1], SECTIONS[i][2]); }

    void type(int cp) {
        Hooks.debug("ui text " + new String(Character.toChars(cp)));
        if (section == 0) recipes.type(cp);
        else if (section == 1) inventory.type(cp);
        else if (section == 2) item.type(cp);
        else if (section == CONFIG) config.type(cp);
        else if (section == FILES) files.type(cp);
        else page().type(cp);
    }

    /** @param k one of the meanings in {@link Keys} */
    void key(int k, boolean ctrl, boolean shift) {
        if (section == 0) {
            if (k == Keys.BACKSPACE) recipes.backspace();
        }
        else if (section == 1) inventory.key(k, ctrl, shift);
        else if (section == 2) item.key(k, ctrl, shift);
        else if (section == CONFIG) config.key(k, ctrl, shift);
        else if (section == FILES) files.key(k, ctrl, shift);
        else page().key(k, ctrl, shift);
    }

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
        recipes.refresh(this);
        item.poll();
        long now = System.currentTimeMillis();
        if (now < hiddenUntil) {
            // A few bursts: many particles live for less than the time shown.
            if (now >= nextBurst && now < hiddenUntil - 700) {
                nextBurst = now + 500;
                meanwhile.run();
            }
            String t = RecipesView.tr("Preview: Esc or a click to return", "Показ: Esc или щелчок — назад");
            rect(4, 4, wide(t, small) + 8, 13, 0x100010, 200);
            text(t, 8, 7, 0xFFFFFF, small);
            return end();
        }
        // A tab that stopped working, for example on leaving a world, gives way to the first.
        if (page() != null && !page().available()) select(0);
        if (dragged != null) dragged.point(this, mx, my, true);
        if (drag != null) drag.point(mx, my, true);
        int gw = sw / scale, gh = sh / scale;
        int ww = Math.max(60, Math.min(W, gw - extraW - 8)), wh = Math.max(40, Math.min(H, gh - extraH - TAB - 8));
        int pw = ww + extraW, ph = wh + extraH, x = (gw - pw) / 2, y = Math.max(TAB + 4, (gh - ph) / 2);

        tabs(x, y, pw, false);
        panel(x, y, pw, ph);
        tabs(x, y, pw, true);
        text(title(section), x + 8, y + 6, 0x404040, scale);
        String info = section == 0 ? recipes.info() : null;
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
            recipes.draw(this, wx, wy, ww, wh);
            strip(wx + (ww - 178) / 2, wy + wh + 5);
        } else if (section == 1) {
            inventory.draw(this, wx, wy, ww, wh);
            inventoryStrip(wx + (ww - 178) / 2, wy + wh + 5);
        } else if (section == 2) {
            item.draw(this, wx, wy, ww, wh);
            itemStrip(wx + (ww - 178) / 2, wy + wh + 5);
        } else if (section == CONFIG) {
            config.draw(this, wx, wy, ww, wh);
            config.strip(this, wx, wy + wh + 5, ww);
        } else if (section == FILES) {
            files.draw(this, wx, wy, ww, wh);
            files.strip(this, wx, wy + wh + 5, ww);
        } else {
            page().draw(this, wx, wy, ww, wh);
            button("cancel", (int) (wx + (ww - 178) / 2) + 130, wy + wh + 5, () -> close = true, RecipesView.tr("Close", "Закрыть"), "Esc");
        }

        if (toast != null && System.currentTimeMillis() < toastUntil) {
            String t = RecipesView.fit(this, toast, pw - 20 - wide(title(section), scale));
            text(t, x + pw - 8 - wide(t, small), y + 6 + Math.floor((7 - 7.0 * small / scale) / 2), 0xA01818, small);
        }

        for (int i = zones.size() - 1; i >= 0; i--) {
            Zone z = zones.get(i);
            if (!over(z.x, z.y, z.w, z.h)) continue;
            if (z.tip.length > 0) tooltip(z.tip, gw, gh);
            break;
        }
        return end();
    }

    /** The tabs; where they are wider than the window, in pages with arrows. */
    private void tabs(int x, int y, int w, boolean front) {
        List<Integer> shown = visible();
        int cap = Math.max(3, (w + 1) / 27), per = shown.size() <= cap ? shown.size() : cap - 2;
        final int count = (shown.size() + per - 1) / per;
        if (tabPage < 0) tabPage = shown.indexOf(section) / per;
        tabPage = Math.max(0, Math.min(tabPage, count - 1));
        List<Integer> here = shown.subList(tabPage * per, Math.min(shown.size(), (tabPage + 1) * per));
        int left = x + (w - (count > 1 ? cap : per) * 27 + 1) / 2, start = count > 1 ? left + 27 : left;
        if (count > 1 && front) {
            arrow("back", left, y - TAB, () -> tabPage = (tabPage + count - 1) % count);
            arrow("forward", left + (cap - 1) * 27, y - TAB, () -> tabPage = (tabPage + 1) % count);
        }
        for (int n = 0; n < here.size(); n++) {
            final int id = here.get(n);
            if (id == section != front) continue;
            int tx = start + n * 27, ty = y - TAB, nth = shown.indexOf(id);
            image(front ? "tab_on" : "tab_off", tx, ty, 255);
            image(SECTIONS[id][0], tx + 5, ty + 9, 255);
            String[] name = {title(id), "FFFFFF"};
            zone(tx, ty, 26, TAB, () -> select(id), nth < 9 ? new String[][] {name, {"Ctrl+" + (nth + 1), "AAAAAA"}} : new String[][] {name});
        }
    }

    private void arrow(String icon, int x, int y, Runnable click) { button(icon, x + 2, y + 5, click, RecipesView.tr("More tabs", "Ещё вкладки"), null); }

    void panel(int x, int y, int w, int h) {
        int[][] r = {
            {2, 0, w - 5, 1, 0}, {0, 2, 1, h - 5, 0}, {3, h - 1, w - 5, 1, 0}, {w - 1, 3, 1, h - 5, 0}, {1, 1, 1, 1, 0}, {w - 3, 1, 1, 1, 0},
            {w - 2, 2, 1, 1, 0}, {1, h - 3, 1, 1, 0}, {2, h - 2, 1, 1, 0}, {w - 2, h - 2, 1, 1, 0},
            {1, 2, w - 3, h - 5, 0xC6C6C6}, {2, 1, w - 5, h - 3, 0xC6C6C6}, {3, 3, w - 4, h - 5, 0xC6C6C6}, {3, h - 3, w - 5, 1, 0xC6C6C6},
            {2, 1, w - 5, 2, 0xFFFFFF}, {1, 2, 2, h - 5, 0xFFFFFF}, {3, 3, 1, 1, 0xFFFFFF},
            {3, h - 3, w - 5, 2, 0x555555}, {w - 3, 3, 2, h - 5, 0x555555}, {w - 4, h - 4, 1, 1, 0x555555}};
        for (int[] q : r) rect(x + q[0], y + q[1], q[2], q[3], q[4]);
    }

    private void strip(int x, int y) {
        button("back", x + 26, y, recipes.hasBack() ? recipes::back : null, RecipesView.tr("Back", "Назад"), null);
        button("forward", x + 52, y, recipes.hasForward() ? recipes::forward : null, RecipesView.tr("Forward", "Вперёд"), null);
        button("search", x + 78, y, recipes.hasQuery() ? recipes::clear : null, RecipesView.tr("Clear the search", "Очистить поиск"), null);
        button("cancel", x + 130, y, () -> close = true, RecipesView.tr("Close", "Закрыть"), "Esc");
    }

    private void inventoryStrip(int x, int y) {
        button("back", x + 26, y, inventory.canUndo() ? item::undoChange : null, RecipesView.tr("Undo the change", "Отменить изменение"), "Ctrl+Z");
        button("cancel", x + 130, y, () -> close = true, RecipesView.tr("Close", "Закрыть"), "Esc");
    }

    private void itemStrip(int x, int y) {
        button("back", x + 26, y, item.canUndo() ? item::undoClicked : null, RecipesView.tr("Undo", "Отменить"), "Ctrl+Z");
        button("copy", x + 52, y, item.canCopy() ? item::copyClicked : null, RecipesView.tr("Copy as /give", "Скопировать как /give"), null);
        button("apply", x + 104, y, item.canApply() ? item::applyClicked : null, item.creates() ? RecipesView.tr("Create", "Создать") : RecipesView.tr("Apply", "Применить"), "Ctrl+S");
        button("cancel", x + 130, y, () -> close = true, RecipesView.tr("Close", "Закрыть"), "Esc");
    }

    void button(String icon, int x, int y, Runnable click, String tip, String more) {
        boolean on = click != null;
        image(!on ? "button_disabled" : over(x, y, 22, 22) ? "button_highlighted" : "button", x, y, 255);
        Art.Sprite s = art.get(icon);
        image(on ? icon : icon + "_off", x + (22 - s.w) / 2.0, y + (22 - s.h) / 2.0, on ? 255 : 89);
        String[] first = {tip, "FFFFFF"};
        zone(x, y, 22, 22, click, more == null ? new String[][] {first} : new String[][] {first, {more, "AAAAAA"}});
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
