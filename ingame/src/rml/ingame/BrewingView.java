package rml.ingame;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/** How each potion is brewed: a searchable list and the chain of ingredients. */
final class BrewingView extends Page {
    private final Editor search = editor("");
    private String chosen;

    BrewingView(Ui ui, ItemView item, RecipesView recipes) { super(ui, item, recipes); }

    @Override boolean available() { return Brewing.has(item.version()); }

    @Override void draw(Ui g, int x, int y, int w, int h) {
        int v = item.version();
        String q = search.text().trim().toLowerCase(Locale.ROOT);
        field(g, search, x, y, 140, tr("Potion or ingredient", "Зелье или предмет"));
        final List<Brewing.Potion> shown = new ArrayList<>();
        List<String> rows = new ArrayList<>();
        Brewing.Potion pick = null;
        for (Brewing.Potion p : Brewing.of(v, Recipes.russian)) {
            if (!q.isEmpty() && !(p.name + " " + p.effect + " " + p.steps).toLowerCase(Locale.ROOT).contains(q)) continue;
            if (p.name.equals(chosen)) pick = p;
            shown.add(p);
            rows.add(p.name);
        }
        if (pick == null && !shown.isEmpty()) pick = shown.get(0);
        list(g, x, y + 15, 140, h - 15, rows, shown.indexOf(pick), n -> chosen = shown.get(n).name);
        int px = x + 146;
        RecipesView.pane(g, px, y, w - 146, h);
        if (pick == null) return;
        int ty = line(g, pick.name, px, y + 5, w - 146, 0xFFFF55);
        ty = line(g, pick.effect, px, ty, w - 146, PLAIN) + 4;
        ty = line(g, tr("Water bottle", "Колба с водой") + " + " + String.join(" + ", pick.steps) + " = " + pick.name, px, ty, w - 146, 0xFFFFFF) + 4;
        for (String s : pick.extra) ty = line(g, s, px, ty, w - 146, 0xD0D0D0);
        if (v >= Version.of(1, 9, 0)) line(g, tr("Fuel of the stand: blaze powder", "Топливо стойки: огненный порошок"), px, ty + 3, w - 146, 0x808080);
    }

    /** A text wrapped at spaces. @return where the next one starts */
    private int line(Ui g, String t, int x, int y, int w, int color) {
        String row = "";
        for (String word : t.split(" ")) {
            if (!row.isEmpty() && g.wide(row + " " + word, g.small) > w - 12) {
                g.text(row, x + 6, y, color, g.small);
                y += 9;
                row = word;
            } else {
                row = row.isEmpty() ? word : row + " " + word;
            }
        }
        g.text(row, x + 6, y, color, g.small);
        return y + 9;
    }
}
