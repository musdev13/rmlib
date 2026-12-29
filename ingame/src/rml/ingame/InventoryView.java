package rml.ingame;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** The player's slots laid out as in the game, and what can be done with the chosen one. */
final class InventoryView {
    private static final int BAD = 0xFF6B6B, PLAIN = 0xA8A8A8, WARN = 0xF0C060;
    private static final long READ_EVERY = 150;

    private final Ui ui;
    private final RecipesView recipes;
    private final ItemView item;
    private final Editor amount = new Editor(false);
    @SuppressWarnings("unchecked")
    private final Map<String, Object>[] slots = (Map<String, Object>[]) new Map<?, ?>[Slots.COUNT];
    private long nextRead;
    private int chosen = -1, moving = -1;

    InventoryView(Ui ui, RecipesView recipes, ItemView item) {
        this.ui = ui;
        this.recipes = recipes;
        this.item = item;
    }

    private static String tr(String en, String ru) { return RecipesView.tr(en, ru); }

    void open() {
        moving = -1;
        nextRead = 0;
    }

    boolean canUndo() { return item.game != null && item.inWorld && !item.history.empty() && !item.busy() && item.rights != Rights.NO; }

    void type(int cp) {
        if (ui.focus == amount && cp >= '0' && cp <= '9') amount.type(cp);
    }

    void key(int k, boolean ctrl, boolean shift) {
        if (item.game == null || !item.inWorld) return;
        if (ctrl && k == Keys.Z) item.undoChange();
        else if (ui.focus == amount) {
            if (k == Keys.ENTER) setCount();
            else amount.key(k, ctrl, shift, Input.current, false);
        }
    }

    void draw(Ui g, int x, int y, int w, int h) {
        if (!item.tick(g, x, y, w, h)) {
            chosen = moving = -1;
            nextRead = 0;
            return;
        }
        GameState game = item.game;
        long now = System.currentTimeMillis();
        if (now >= nextRead) {
            nextRead = now + READ_EVERY;
            try {
                for (int i = 0; i < Slots.COUNT; i++) slots[i] = game.get(i);
                if (chosen < 0) pick(game.slot());
                else if (g.focus != amount) amount.set(slots[chosen] == null ? "" : "" + ItemData.count(slots[chosen]));
            } catch (Exception e) {
                item.problem(e);
            }
        }
        int ph = h - 12, gw = 22 + 162 + 22;
        RecipesView.pane(g, x, y, gw, ph);
        int top = y + Math.max(2, (ph - 76) / 2);
        for (int i = 0; i < 27; i++) slot(g, 9 + i, x + 22 + i % 9 * 18, top + i / 9 * 18);
        for (int i = 0; i < 9; i++) slot(g, i, x + 22 + i * 18, top + 58);
        for (int i = 0; i < 4; i++) if (game.has(Slots.ARMOUR + i)) slot(g, Slots.ARMOUR + i, x + 2, top + (3 - i) * 18 + (i == 0 ? 4 : 0));
        if (game.has(Slots.OFFHAND)) slot(g, Slots.OFFHAND, x + gw - 20, top + 58);
        actions(g, x + gw + 4, y, w - gw - 4, ph);
        status(g, x, y + h - 12, w);
    }

    private Book.Item entry(Map<String, Object> m) {
        Book b = recipes.data.book;
        if (b == null || m == null) return null;
        String id = ItemData.id(m);
        int d = item.game.kind() == ItemData.Kind.MODERN ? 0 : ItemData.damage(item.game.kind(), m);
        Book.Item i = d == 0 ? null : b.items.get(id + ":" + d);
        return i != null ? i : b.items.get(id);
    }

    private String name(Ui g, Map<String, Object> m) {
        String n = ItemData.name(item.game.kind(), m).replaceAll("§.", "");
        Book.Item e = entry(m);
        return !n.isEmpty() && g.art.can(n) ? n : e == null ? ItemData.id(m) : RecipesView.name(g, e);
    }

    private String[][] tip(Ui g, int slot) {
        Map<String, Object> m = slots[slot];
        String where = Slots.label(slot, Recipes.russian);
        if (m == null) return new String[][] {{where, "AAAAAA"}};
        ItemData.Kind k = item.game.kind();
        List<String[]> l = new ArrayList<>();
        l.add(new String[] {name(g, m), "FFFFFF"});
        if (k != ItemData.Kind.OLD) {
            for (Map.Entry<String, Integer> e : Enchants.of(k, m).entrySet()) l.add(new String[] {item.enchantment(g, e.getKey()) + " " + e.getValue(), "AAAAAA"});
            String lore = ItemData.lore(k, m).replaceAll("§.", "");
            if (!lore.isEmpty() && g.art.can(lore)) l.add(new String[] {lore, "AA00AA"});
        }
        int max = item.game.durability(m);
        if (max > 0) l.add(new String[] {tr("Durability ", "Прочность ") + (max - ItemData.damage(k, m)) + " / " + max, "AAAAAA"});
        l.add(new String[] {ItemData.id(m) + ", " + where, "555555"});
        return l.toArray(new String[0][]);
    }

    private void slot(Ui g, final int i, double x, double y) {
        g.rect(x, y, 18, 18, 0x373737);
        g.rect(x + 1, y + 1, 17, 17, 0xFFFFFF);
        g.rect(x + 1, y + 1, 16, 16, i == moving ? 0x8F7A30 : i == chosen ? 0x4C6E9A : g.over(x, y, 18, 18) ? 0xA8A8A8 : 0x8B8B8B);
        Map<String, Object> m = slots[i];
        if (m != null) {
            Book.Item e = entry(m);
            if (e != null) recipes.picture(g, e, x + 1, y + 1);
            else g.text("?", x + 6.5, y + 5.5, 0xFFFFFF, g.scale);
            int max = item.game.durability(m), damage = max > 0 ? ItemData.damage(item.game.kind(), m) : 0;
            if (damage > 0) {
                double left = Math.max(0, 1 - damage / (double) max);
                g.rect(x + 3, y + 14, 13, 2, 0);
                g.rect(x + 3, y + 14, Math.round(13 * left), 1, (int) (255 * (1 - left)) << 16 | (int) (255 * left) << 8);
            }
            int count = ItemData.count(m);
            if (count != 1) {
                String t = "" + count;
                double tx = x + 18 - g.wide(t, g.small);
                g.text(t, tx + 0.5, y + 12.5, 0x303030, g.small);
                g.text(t, tx, y + 12, 0xFFFFFF, g.small);
            }
        }
        g.zone(x, y, 18, 18, () -> click(i), tip(g, i));
    }

    private void pick(int i) {
        chosen = i;
        amount.set(slots[i] == null ? "" : "" + ItemData.count(slots[i]));
    }

    private void click(int i) {
        ui.focus = null;
        if (moving >= 0 && moving != i) {
            int from = moving;
            moving = -1;
            item.run(Change.swap(from, slots[from], i, slots[i]), () -> {
                pick(i);
                nextRead = 0;
            });
            nextRead = 0;
            return;
        }
        moving = -1;
        pick(i);
        Hooks.debug("inventory slot " + i + (slots[i] == null ? " empty" : " " + Snbt.line(slots[i])));
    }

    private void write(Map<String, Object> m) {
        item.run(Change.one(chosen, slots[chosen], m), () -> {
            pick(chosen);
            nextRead = 0;
        });
        nextRead = 0;
    }

    @SuppressWarnings("unchecked")
    private Map<String, Object> copy() { return (Map<String, Object>) Snbt.copy(slots[chosen]); }

    private int free() {
        for (int i = 0; i < Slots.ARMOUR; i++) if (slots[i] == null) return i;
        return -1;
    }

    private void duplicate() {
        final int to = free();
        item.run(Change.one(to, null, copy()), () -> nextRead = 0);
        nextRead = 0;
    }

    private void repair() {
        Map<String, Object> m = copy();
        try {
            ItemData.damage(item.game.kind(), m, "0");
        } catch (ItemData.Problem p) {
            item.problem(p);
            return;
        }
        write(m);
    }

    private void setCount() {
        if (chosen < 0 || slots[chosen] == null) return;
        Map<String, Object> m = copy();
        try {
            ItemData.count(m, amount.text(), item.game.maxStack(m));
        } catch (ItemData.Problem p) {
            item.problem(p);
            return;
        }
        if (!m.equals(slots[chosen])) write(m);
    }

    /** A button; {@code why} greys it out and says why on hover. */
    private void action(Ui g, String t, double x, double y, double w, String why, boolean on, Runnable click) {
        boolean over = g.over(x, y, w, 13), off = why != null;
        g.rect(x, y, w, 13, 0);
        g.rect(x + 1, y + 1, w - 2, 11, off ? 0x3A3A3A : on ? 0x8F7A30 : over ? 0x7F88BF : 0x6F6F6F);
        g.text(RecipesView.fit(g, t, w - 8), x + 5, y + 6.5 - 3.5 * g.small / g.scale, off ? 0x777777 : 0xFFFFFF, g.small);
        if (off) g.zone(x, y, w, 13, why.isEmpty() ? null : () -> item.say(BAD, why), why.isEmpty() ? new String[0][] : wrap(why));
        else g.zone(x, y, w, 13, click);
    }

    private static String[][] wrap(String t) {
        List<String[]> l = new ArrayList<>();
        StringBuilder line = new StringBuilder();
        for (String word : t.split(" ")) {
            if (line.length() + word.length() > 34) {
                l.add(new String[] {line.toString(), "FF8080"});
                line.setLength(0);
            }
            line.append(line.length() > 0 ? " " : "").append(word);
        }
        l.add(new String[] {line.toString(), "FF8080"});
        return l.toArray(new String[0][]);
    }

    private void actions(Ui g, int x, int y, int w, int h) {
        RecipesView.pane(g, x, y, w, h);
        if (chosen < 0) return;
        Map<String, Object> m = slots[chosen];
        g.text(RecipesView.fit(g, m == null ? tr("Empty slot", "Пустой слот") : name(g, m), w - 10), x + 5, y + 5, 0xD8D8D8, g.small);
        g.text(RecipesView.fit(g, Slots.label(chosen, Recipes.russian), w - 10), x + 5, y + 14, 0x8C8C8C, g.small);
        double half = (w - 12) / 2.0, left = x + 4, right = x + 8 + half, by = y + 25;
        String none = m == null ? "" : null, busy = item.busy() ? "" : null;
        String edit = item.forbidden() != null ? item.forbidden() : null;
        String write = none != null ? none : busy != null ? busy : item.unable(m, 1);
        action(g, m == null ? tr("Create", "Создать") : tr("Edit", "Править"), left, by, half, edit, false, () -> ui.edit(chosen));
        action(g, tr("Move/swap", "Перенести"), right, by, half, moving >= 0 ? null : none != null ? none : busy != null ? busy : item.unable(m, 2), moving >= 0, () -> {
            moving = moving >= 0 ? -1 : chosen;
        });
        action(g, tr("Duplicate", "Копия"), left, by + 16, half, write != null ? write : free() < 0 ? tr("No free slot", "Нет свободного слота") : null, false, this::duplicate);
        int max = m == null ? 0 : item.game.durability(m);
        action(g, tr("Repair", "Починить"), right, by + 16, half, write != null ? write : max == 0 || ItemData.damage(item.game.kind(), m) == 0 ? "" : null, false, this::repair);
        action(g, tr("Delete", "Удалить"), left, by + 32, half, write, false, () -> write(null));
        g.text(tr("Count", "Кол-во"), left + 1, by + 52, 0x8C8C8C, g.small);
        double fx = left + 6 + g.wide(tr("Count", "Кол-во"), g.small);
        amount.draw(g, fx, by + 48, 26, 13, null, g.focus == amount, write != null);
        action(g, "OK", fx + 28, by + 48, 20, write, false, this::setCount);
    }

    private void status(Ui g, int x, int y, int w) {
        String t = item.message();
        int color = item.messageColor();
        if (t == null) {
            color = PLAIN;
            if (item.forbidden() != null) {
                color = BAD;
                t = item.forbidden();
            } else if (moving >= 0) {
                color = WARN;
                t = tr("Click where to put it", "Щёлкните, куда положить");
            } else if (item.busy()) {
                t = tr("Waiting for the game...", "Жду ответа игры...");
            } else if (item.local) {
                t = tr("Your own world: changes are saved with it", "Ваш мир: изменения сохранятся вместе с ним");
            } else if (item.creative()) {
                t = tr("Server, creative mode: changes go through the creative inventory", "Сервер, творческий режим: изменения идут через творческий инвентарь");
            } else {
                color = WARN;
                t = tr("Server: one command per change; moving is not offered", "Сервер: по одной команде на изменение; переноса нет");
            }
        }
        g.text(RecipesView.fit(g, t, w - 4), x + 2, y + 4, color, g.small);
    }
}
