package rml.ingame;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** Named places of the world or server: save where you stand, rename, delete, copy, go there. */
final class PointsView extends Page {
    private final Store store = Store.of("points.snbt");
    private final Editor name = editor("");
    private List<Map<String, Object>> all = new ArrayList<>();
    private final ArrayDeque<Object[]> deleted = new ArrayDeque<>();
    private String broken, place;
    /** An index into {@link #all}, or -1. */
    private int chosen = -1;

    PointsView(Ui ui, ItemView item, RecipesView recipes) { super(ui, item, recipes); }

    @Override boolean available() { return item.game != null && (!item.inWorld || at() != null); }

    private double[] at() {
        try {
            return item.game.position();
        } catch (Exception e) {
            return null;
        }
    }

    @Override void open() {
        place = null;
        chosen = -1;
        try {
            all = store.load();
            broken = null;
        } catch (ItemData.Problem p) {
            all = new ArrayList<>();
            broken = tr(p.en, p.ru);
        }
    }

    @Override void draw(Ui g, int x, int y, int w, int h) {
        if (!item.tick(g, x, y, w, h)) return;
        double[] at = at();
        if (at == null) return;
        if (place == null) {
            try {
                place = item.game.place();
            } catch (Exception e) {
                item.problem(e);
                return;
            }
        }
        final List<Integer> mine = Points.of(all, place);
        List<String> rows = new ArrayList<>();
        for (int i : mine) rows.add(all.get(i).get("name") + "   " + Points.where(all.get(i)));
        list(g, x, y, w - 96, h - 30, rows, mine.indexOf(chosen), n -> {
            chosen = mine.get(n);
            name.set(String.valueOf(all.get(chosen).get("name")));
        });
        Map<String, Object> p = mine.contains(chosen) ? all.get(chosen) : null;
        int bx = x + w - 92;
        String typed = name.text().trim();
        field(g, name, x, y + h - 27, w - 96, tr("Name of the point", "Имя точки"));
        button(g, tr("Save here", "Сохранить тут"), bx, y + h - 27, 92, false, broken == null ? () -> change(l -> {
            l.add(Points.make(place, typed.isEmpty() ? tr("Point ", "Точка ") + (mine.size() + 1) : typed, at));
            chosen = l.size() - 1;
        }) : null);
        button(g, tr("Rename", "Переименовать"), bx, y, 92, false, p != null && !typed.isEmpty() ? () -> change(l -> l.get(chosen).put("name", typed)) : null);
        button(g, tr("Delete", "Удалить"), bx, y + 16, 92, false, p != null ? () -> change(l -> {
            deleted.push(new Object[] {chosen, l.remove(chosen)});
            chosen = -1;
        }) : null);
        button(g, tr("Undo delete", "Вернуть"), bx, y + 32, 92, false, deleted.isEmpty() || broken != null ? null : () -> change(this::restore));
        button(g, tr("Copy", "Копировать"), bx, y + 48, 92, false, p != null ? () -> copy(Points.where(p)) : null);
        String tp = p == null ? null : Points.teleport(item.version(), item.name(), p), why = tp == null ? null : item.blocked("tp");
        // Where there is no teleport command, or no right to it, the button is not to be pressed.
        if (item.version() >= Commands.V13 && !(item.local && item.game.kind() == ItemData.Kind.OLD))
            button(g, tr("Teleport", "Телепорт"), bx, y + 64, 92, false, tp != null && why == null ? () -> item.order(tp) : null, why == null ? new String[0] : new String[] {why});
        g.text(RecipesView.fit(g, Points.where(Points.make("", "", at)), 92), bx, y + 84, 0xC0C0C0, g.small);
        status(g, x, y + h - 12, w, broken != null ? broken : why, BAD);
    }

    @SuppressWarnings("unchecked")
    private void restore(List<Map<String, Object>> l) {
        Object[] d = deleted.pop();
        chosen = Math.min((Integer) d[0], l.size());
        l.add(chosen, (Map<String, Object>) d[1]);
    }

    private interface Edit { void on(List<Map<String, Object>> list); }

    /** Changes a fresh copy of the file's list; what is shown follows what was saved. */
    private void change(Edit e) {
        try {
            List<Map<String, Object>> l = store.load();
            e.on(l);
            store.save(l);
            all = l;
        } catch (ItemData.Problem p) {
            item.problem(p);
        }
    }
}
