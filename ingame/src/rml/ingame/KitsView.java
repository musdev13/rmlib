package rml.ingame;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** Saved sets of stacks: the list on the left, the slots of the chosen one, or of the inventory to save from. */
final class KitsView extends Page {
    private static final long BETWEEN = 600;
    private final Store store = Store.of("kits.snbt");
    private final Editor name = editor("");
    private List<Map<String, Object>> kits = new ArrayList<>();
    private String broken;
    /** The chosen kit, or -1 for the inventory as it is. */
    private int chosen = -1;
    private final boolean[] left = new boolean[Slots.COUNT];
    private final ArrayDeque<Object[]> deleted = new ArrayDeque<>();
    private final ArrayDeque<String> queue = new ArrayDeque<>();
    private long next;
    private String report;

    KitsView(Ui ui, ItemView item, RecipesView recipes) { super(ui, item, recipes); }

    @Override boolean available() { return item.game != null; }

    @Override void open() {
        try {
            kits = store.load();
            broken = null;
        } catch (ItemData.Problem p) {
            kits = new ArrayList<>();
            broken = tr(p.en, p.ru);
        }
        chosen = Math.min(chosen, kits.size() - 1);
    }

    @SuppressWarnings("unchecked")
    @Override void draw(Ui g, int x, int y, int w, int h) {
        if (!item.tick(g, x, y, w, h)) {
            queue.clear();
            return;
        }
        send();
        Map<String, Object>[] now = (Map<String, Object>[]) new Map<?, ?>[Slots.COUNT];
        try {
            for (int i = 0; i < Slots.COUNT; i++) now[i] = item.game.get(i);
        } catch (Exception e) {
            item.problem(e);
        }
        List<String> rows = new ArrayList<>();
        rows.add(tr("Inventory now", "Инвентарь сейчас"));
        for (Map<String, Object> k : kits) rows.add(String.valueOf(k.get("name")));
        list(g, x, y, 120, h - 46, rows, chosen + 1, n -> {
            chosen = n - 1;
            report = null;
        });
        field(g, name, x, y + h - 43, 120, tr("Name of a new kit", "Имя нового набора"));
        boolean any = false;
        for (int i = 0; i < Slots.COUNT; i++) any |= now[i] != null && !left[i];
        button(g, tr("Save inventory", "Сохранить"), x, y + h - 28, 120, false, broken == null && any && !name.text().trim().isEmpty() ? () -> save(now) : null);

        int gx = x + 126;
        Map<String, Object>[] view = chosen < 0 ? now : Kits.slots(kits.get(chosen));
        for (int i = 9; i < 36; i++) slot(g, i, view[i], gx + 22 + (i - 9) % 9 * 18, y + (i - 9) / 9 * 18);
        for (int i = 0; i < 9; i++) slot(g, i, view[i], gx + 22 + i * 18, y + 58);
        for (int i = 0; i < 4; i++) if (item.game.has(Slots.ARMOUR + i)) slot(g, Slots.ARMOUR + i, view[Slots.ARMOUR + i], gx, y + (3 - i) * 18 + (i == 0 ? 4 : 0));
        if (item.game.has(Slots.OFFHAND)) slot(g, Slots.OFFHAND, view[Slots.OFFHAND], gx + 186, y + 58);

        boolean other = chosen >= 0 && !item.game.kind().name().equals(kits.get(chosen).get("kind"));
        String why = other ? tr("Saved in another version of the game", "Сохранён в другой версии игры") : item.forbidden();
        button(g, tr("Give", "Выдать"), gx, y + 84, 80, false, chosen >= 0 && why == null && !item.busy() && queue.isEmpty() ? () -> give(now, view) : null,
                chosen >= 0 && why != null ? new String[] {why} : new String[0]);
        button(g, tr("Delete", "Удалить"), gx + 84, y + 84, 80, false, chosen >= 0 && broken == null ? this::delete : null);
        button(g, tr("Undo delete", "Вернуть"), gx + 168, y + 84, 80, false, !deleted.isEmpty() && broken == null ? this::restore : null);
        if (report != null) {
            double ty = y + 102;
            String rest = report;
            while (!rest.isEmpty() && ty < y + h - 22) {
                int cut = rest.length();
                while (cut > 1 && g.wide(rest.substring(0, cut), g.small) > w - 130) cut--;
                g.text(rest.substring(0, cut), gx, ty, WARN, g.small);
                rest = rest.substring(cut);
                ty += 10;
            }
        }
        status(g, x, y + h - 12, w, broken != null ? broken : chosen < 0 ? tr("Click slots to leave them out of a new kit", "Щёлкните слоты, чтобы не брать их в набор") : why,
                broken != null || why != null ? BAD : PLAIN);
    }

    private void slot(Ui g, final int i, Map<String, Object> m, double x, double y) {
        g.rect(x, y, 18, 18, 0x373737);
        g.rect(x + 1, y + 1, 17, 17, 0xFFFFFF);
        g.rect(x + 1, y + 1, 16, 16, chosen < 0 && m != null && !left[i] ? 0x4C6E9A : 0x8B8B8B);
        String[][] tip = {{Slots.label(i, Recipes.russian), "AAAAAA"}};
        if (m != null) {
            Book.Item e = entry(m);
            if (e != null) recipes.picture(g, e, x + 1, y + 1);
            else g.text("?", x + 6.5, y + 5.5, 0xFFFFFF, g.scale);
            if (ItemData.count(m) != 1) {
                String t = "" + ItemData.count(m);
                g.text(t, x + 18 - g.wide(t, g.small), y + 12, 0xFFFFFF, g.small);
            }
            tip = new String[][] {{title(g, m) + " x" + ItemData.count(m), "FFFFFF"}, {Slots.label(i, Recipes.russian), "555555"}};
        }
        g.zone(x, y, 18, 18, () -> {
            if (chosen < 0) left[i] = !left[i];
        }, tip);
    }

    private Book.Item entry(Map<String, Object> m) {
        Book b = recipes.data.book;
        if (b == null) return null;
        int d = item.game.kind() == ItemData.Kind.MODERN ? 0 : ItemData.damage(item.game.kind(), m);
        Book.Item i = d == 0 ? null : b.items.get(ItemData.id(m) + ":" + d);
        return i != null ? i : b.items.get(ItemData.id(m));
    }

    private String title(Ui g, Map<String, Object> m) {
        Book.Item e = entry(m);
        return e == null ? ItemData.id(m) : RecipesView.name(g, e);
    }

    private void save(Map<String, Object>[] now) {
        try {
            List<Map<String, Object>> l = store.load();
            String n = name.text().trim(), free = n;
            for (int i = 2; named(l, free); i++) free = n + " " + i;
            l.add(Kits.make(free, item.game.kind(), now, i -> !left[i]));
            store.save(l);
            kits = l;
            chosen = l.size() - 1;
            name.set("");
            item.say(GOOD, tr("Saved: ", "Сохранён: ") + free);
        } catch (ItemData.Problem p) {
            item.problem(p);
        }
    }

    private static boolean named(List<Map<String, Object>> l, String n) {
        for (Map<String, Object> k : l) if (n.equals(k.get("name"))) return true;
        return false;
    }

    private void delete() {
        try {
            List<Map<String, Object>> l = new ArrayList<>(kits);
            Map<String, Object> k = l.remove(chosen);
            store.save(l);
            deleted.push(new Object[] {chosen, k});
            kits = l;
            chosen = -1;
            item.say(GOOD, tr("Deleted: ", "Удалён: ") + k.get("name"));
        } catch (ItemData.Problem p) {
            item.problem(p);
        }
    }

    @SuppressWarnings("unchecked")
    private void restore() {
        try {
            List<Map<String, Object>> l = store.load();
            Object[] d = deleted.peek();
            int at = Math.min((Integer) d[0], l.size());
            l.add(at, (Map<String, Object>) d[1]);
            store.save(l);
            deleted.pop();
            kits = l;
            chosen = at;
        } catch (ItemData.Problem p) {
            item.problem(p);
        }
    }

    /** Into free slots: written where the menu may write several, else one /give each. */
    @SuppressWarnings("unchecked")
    private void give(Map<String, Object>[] now, Map<String, Object>[] kit) {
        Kits.Plan p = Kits.plan(kit, i -> item.game.has(i) && now[i] == null);
        List<String> skipped = new ArrayList<>();
        for (Map<String, Object> m : p.unfit) skipped.add(ItemData.id(m));
        report = null;
        try {
            if (p.slots.isEmpty()) {
                report = tr("No free slot; nothing given", "Нет свободных слотов: ничего не выдано");
                return;
            }
            if (item.unable(p.items.get(0), 2) == null) {
                List<int[]> at = new ArrayList<>();
                List<Map<String, Object>> want = new ArrayList<>();
                for (int n = 0; n < p.slots.size(); n++) {
                    try {
                        want.add(item.game.normal(p.items.get(n)));
                        at.add(new int[] {p.slots.get(n)});
                    } catch (ItemData.Problem bad) {
                        skipped.add(ItemData.id(p.items.get(n)));
                    }
                }
                if (!want.isEmpty()) {
                    int[] slots = new int[at.size()];
                    for (int n = 0; n < slots.length; n++) slots[n] = at.get(n)[0];
                    item.run(new Change(slots, (Map<String, Object>[]) new Map<?, ?>[slots.length], want.toArray((Map<String, Object>[]) new Map<?, ?>[0])), null);
                }
            } else {
                String to = Commands.self(item.version(), item.name());
                for (Map<String, Object> m : p.items) {
                    try {
                        queue.add(ItemData.command(item.game.kind(), to, -1, m));
                    } catch (ItemData.Problem bad) {
                        skipped.add(ItemData.id(m));
                    }
                }
            }
            if (!skipped.isEmpty()) report = tr("Did not fit or cannot be given: ", "Не поместилось или не выдать: ") + String.join(", ", skipped);
        } catch (Exception e) {
            item.problem(e);
        }
    }

    private void send() {
        if (queue.isEmpty() || System.currentTimeMillis() < next) return;
        next = System.currentTimeMillis() + BETWEEN;
        if (!item.order(queue.poll())) queue.clear();
    }
}
